---- MODULE SymmetricWorkers ----
EXTENDS Naturals, FiniteSets, TLC
CONSTANT Workers
VARIABLE active
Init == active = {}
Start(w) == /\ w \notin active /\ active' = active \cup {w}
Stop(w) == /\ w \in active /\ active' = active \ {w}
Next == \E w \in Workers: Start(w) \/ Stop(w)
WorkerSymmetry == Permutations(Workers)
Valid == active \subseteq Workers
====
