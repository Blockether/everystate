---- MODULE StaleCache ----
EXTENDS Integers, FiniteSets
VARIABLES data, cache, invalidation

Init == /\ data = [key |-> "plan", version |-> -1]
        /\ cache = data /\ invalidation = {}
Update == /\ invalidation = {} /\ data.version < 11
          /\ data' = [data EXCEPT !.version = @ + 1]
          /\ invalidation' = {data'.version}
          /\ UNCHANGED cache
Deliver == /\ invalidation # {} /\ cache' = data
           /\ invalidation' = {} /\ UNCHANGED data
Miss == /\ data.version = 11 /\ invalidation # {}
        /\ invalidation' = {} /\ UNCHANGED <<data, cache>>
Next == Update \/ Deliver \/ Miss
ValidWhenClean == invalidation = {} => cache = data
====
