---
"everystate": patch
---

A temporal property whose counterexample is a finite behaviour, such as `[](P => []Q)` in a specification without fairness, is now reported during the search, when the state that completes the counterexample is expanded, as TLC does: the trace ends in that state and the exit status is 12. Before, such a violation was found only when the state graph was checked, which never happened in a model with an unbounded state space.
