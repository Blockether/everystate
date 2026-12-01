---- MODULE Deadlock ----
EXTENDS Naturals
VARIABLES left, right
Init == /\ left = 0 /\ right = 0
TakeLeft == /\ left = 0 /\ left' = 1 /\ UNCHANGED right
TakeRight == /\ right = 0 /\ right' = 1 /\ UNCHANGED left
Next == TakeLeft \/ TakeRight
====
