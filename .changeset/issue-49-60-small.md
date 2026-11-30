---
"everystate": patch
---

`IsFiniteSet` and `Cardinality` of `kSubset(k, S)` over a finite `S` too large to enumerate give TLC's answers instead of FALSE and an error, and `SUBSET A = SUBSET B` is decided from the bases. In a postcondition after a run without a violation, `TLCExt!CounterExample` is the empty graph `[action |-> {}, state |-> {}]`, and `TLCExt!ToTrace` turns a counterexample's states into a sequence.
