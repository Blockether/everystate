---
"everystate": patch
---

A function whose domain is a set of strings prints in record form only when every key is a name, as TLC does; otherwise as `("72" :> 1 @@ ...)`. The old output `["72" |-> 1]` was not TLA+.
