---- MODULE EmptyInit ----
EXTENDS Naturals
VARIABLE x
Init == x \in {}
Next == x' = x + 1
Safe == x < 0
====
