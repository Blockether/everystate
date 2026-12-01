---- MODULE ExitRequested ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == /\ x < 20 /\ IF x = 5 THEN TLCSet("exit", TRUE) ELSE TRUE
        /\ x' = x + 1
Safe == x < 10
====
