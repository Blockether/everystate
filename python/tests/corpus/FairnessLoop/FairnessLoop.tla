---- MODULE FairnessLoop ----
EXTENDS Naturals
VARIABLES phase
Init == phase = 0
Start == /\ phase = 0 /\ phase' = 1
Finish == /\ phase = 1 /\ phase' = 2
Retry == /\ phase = 1 /\ phase' = 0
Done == /\ phase = 2 /\ UNCHANGED phase
Next == Start \/ Finish \/ Retry \/ Done
Spec == Init /\ [][Next]_phase /\ WF_phase(Start) /\ WF_phase(Finish) /\ SF_phase(Retry)
EventuallyDone == <>(phase = 2)
====
