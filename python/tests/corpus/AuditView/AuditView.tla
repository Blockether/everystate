---- MODULE AuditView ----
EXTENDS Naturals
VARIABLES phase, via
Init == /\ phase = 0 /\ via = "none"
Advance1 == /\ phase < 4 /\ phase' = phase + 1 /\ via' = "worker 1"
Advance2 == /\ phase < 4 /\ phase' = phase + 1 /\ via' = "worker 2"
Next == Advance1 \/ Advance2
Visible == phase
Bound == phase \in 0..4
====
