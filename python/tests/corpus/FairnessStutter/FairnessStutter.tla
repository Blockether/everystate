---- MODULE FairnessStutter ----
EXTENDS Naturals
VARIABLE phase
Init == phase = 0
Begin == /\ phase = 0 /\ phase' = 1
Complete == /\ phase = 1 /\ phase' = 2
Next == Begin \/ Complete
Spec == Init /\ [][Next]_phase /\ WF_phase(Begin)
EventuallyDone == <>(phase = 2)
====
