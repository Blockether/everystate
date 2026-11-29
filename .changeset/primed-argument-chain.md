---
"everystate": patch
---

Action properties and action constraints: a value computed from the next state (such as an argument `x'` passed down a chain of definitions) is now computed once per step instead of at every use. A property that took 42 s on a two-state model now takes 0.02 s (#31).
