---
"everystate": patch
---

Fix wrong results with set filters over a product, a function set, a record set or `SUBSET` whose predicate reads the state. A definition holding such a set could keep its value from an earlier state, which gave missed and false invariant violations and wrong state counts (#10, #15, #18), and such a set assigned to a variable in `Init` failed with "identifier is either undefined" (#3).
