---
"everystate": patch
---

An initial state is checked as soon as it is found, as in TLC, instead of after all of them have been collected: a violation in an early initial state is reported even when a later one cannot be computed or the set of initial states does not fit in memory, and an invariant that reads what `Init` set with `TLCSet` sees the value for its own state. With `-workers N` the initial states are still collected first when nothing in `Init` or the checks can have an effect.
