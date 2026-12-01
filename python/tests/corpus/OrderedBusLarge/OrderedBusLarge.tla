---- MODULE OrderedBusLarge ----
EXTENDS Naturals, Sequences
CONSTANT MaxMessages, Senders
VARIABLES sent, pending, received

Init == /\ sent = [s \in Senders |-> 0]
        /\ pending = [s \in Senders |-> <<>>]
        /\ received = [s \in Senders |-> <<>>]
Send(s) == /\ sent[s] < MaxMessages
           /\ sent' = [sent EXCEPT ![s] = @ + 1]
           /\ pending' = [pending EXCEPT ![s] = Append(@, [kind |-> "event", index |-> sent[s] + 1])]
           /\ UNCHANGED received
Receive(s) == /\ pending[s] # <<>>
              /\ pending' = [pending EXCEPT ![s] = Tail(@)]
              /\ received' = [received EXCEPT ![s] = Append(@, Head(pending[s]).index)]
              /\ UNCHANGED sent
Next == \E s \in Senders: Send(s) \/ Receive(s)
PerSenderOrder == \A s \in Senders:
    /\ received[s] = [i \in 1..Len(received[s]) |-> i]
    /\ Len(received[s]) + Len(pending[s]) = sent[s]
====
