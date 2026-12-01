---
"everystate": patch
---

A liveness counterexample names its property also when the property is quantified over a set, such as `\A j \in Jobs : <>(state[j] = "done")`. The checker splits such a property into one part for each element, and the result had no name before.
