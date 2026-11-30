---
"everystate": patch
---

`TLCExt!TLCDefer(expr)` no longer evaluates `expr` for every candidate successor: simulation runs the expression last deferred for the successor it chooses, once per step, and breadth-first search runs none, as in TLC. `TLCExt!TLCFP(v)` is a 32-bit fingerprint of the value instead of 0 (equal values give equal numbers; they are not TLC's numbers, which depend on its randomly chosen polynomial).
