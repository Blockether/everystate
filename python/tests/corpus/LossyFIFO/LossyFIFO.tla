---- MODULE LossyFIFO ----
EXTENDS Naturals, Sequences
CONSTANT Limit
VARIABLES sent, seen, inflight

vars == <<sent, seen, inflight>>
Init == /\ sent = 0 /\ seen = <<>> /\ inflight = <<>>
Send == /\ sent < Limit /\ sent' = sent + 1 /\ UNCHANGED <<seen, inflight>>
Transmit == /\ Len(seen) + Len(inflight) < sent /\ Len(inflight) < 2
            /\ inflight' = Append(inflight, Len(seen) + Len(inflight) + 1)
            /\ UNCHANGED <<sent, seen>>
Lose == /\ inflight # <<>> /\ inflight' = <<>> /\ UNCHANGED <<sent, seen>>
Receive == /\ inflight # <<>> /\ seen' = Append(seen, Head(inflight))
           /\ inflight' = Tail(inflight) /\ UNCHANGED sent
Next == Send \/ Transmit \/ Lose \/ Receive
Spec == Init /\ [][Next]_vars /\ WF_vars(Send) /\ WF_vars(Transmit) /\ SF_vars(Receive)
InOrder == seen = [i \in 1..Len(seen) |-> i]
AllArrive == <>(Len(seen) = Limit)
====
