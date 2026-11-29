---
"everystate": patch
---

Liveness: a disjunction of `[]<>` formulas is checked as one `[]<>` of the disjunction (and a conjunction of `<>[]` as one `<>[]`), as TLC does. Fairness written by hand as `[]<>~G \/ []<><<A>>_v` over 17 or more actions no longer fails with "The temporal formula is too large to check" (#19).
