---
"everystate": patch
---

A filtered set over a product, `SUBSET` or function set whose predicate reads the state through a LET name, an operator argument or the substitution of an instance was taken for a constant and kept the value of the first state it was made in: false invariant violations, missed states, or an "identifier is undefined" error where TLC passes. The level of such delayed bindings is now counted when the set is made, and a zero-argument definition is cached only when its level is constant, as in TLC.
