---- MODULE LeaseQueueDuplicate ----
EXTENDS Naturals, Sequences
CONSTANT Workers
VARIABLES lease, delivered, attempted, acked

vars == <<lease, delivered, attempted, acked>>
Init == /\ lease = "free" /\ delivered = <<>> /\ attempted = FALSE /\ acked = FALSE

Acquire(w) == /\ ~acked /\ lease = "free"
              /\ lease' = w /\ UNCHANGED <<delivered, attempted, acked>>
Deliver(w) == /\ lease = w /\ ~attempted /\ ~acked
              /\ delivered' = IF Len(delivered) < 2
                   THEN Append(delivered, [worker |-> w, task |-> "job"])
                   ELSE delivered
              /\ attempted' = TRUE
              /\ UNCHANGED <<lease, acked>>
Ack(w) == /\ lease = w /\ attempted /\ ~acked
          /\ acked' = TRUE /\ UNCHANGED <<lease, delivered, attempted>>
Expire(w) == /\ lease = w /\ ~acked
             /\ lease' = "free" /\ attempted' = FALSE
             /\ UNCHANGED <<delivered, acked>>
Next == \E w \in Workers: Acquire(w) \/ Deliver(w) \/ Ack(w) \/ Expire(w)
Progress == /\ WF_vars(\E w \in Workers: Acquire(w))
            /\ \A w \in Workers: SF_vars(Deliver(w)) /\ SF_vars(Ack(w))
Spec == Init /\ [][Next]_vars /\ Progress
AtMostOnce == Len(delivered) <= 1
AtLeastOnce == <>(Len(delivered) > 0)
EventuallyAcknowledged == <>acked
====
