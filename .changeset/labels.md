---
"everystate": patch
---

Labels and subexpression selectors (TLA+ version 2) are supported: `lab:: expr`, `lab(x):: expr`, `Op!lab(x)`, `Op!2`, `Op!<<`, `Op!>>`, `Op!@`, `Op!:`, `Op!(x)`, also through instances. They are resolved when the specification is loaded and cost nothing during the search. TLC's `suite/test206`, `test209`, `test219` and `test219a` now give TLC's result.
