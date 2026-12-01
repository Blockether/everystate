---- MODULE RetryGridLarge ----
EXTENDS Naturals
CONSTANT Limit, Window
VARIABLES queued, acknowledged, retries
Init == /\ queued = 0 /\ acknowledged = 0 /\ retries = 0
Submit == /\ queued < Limit /\ queued' = queued + 1
          /\ UNCHANGED <<acknowledged, retries>>
Acknowledge == /\ acknowledged < queued /\ acknowledged' = acknowledged + 1
               /\ UNCHANGED <<queued, retries>>
Retry == /\ retries < Limit /\ retries' = retries + 1
         /\ UNCHANGED <<queued, acknowledged>>
Next == Submit \/ Acknowledge \/ Retry
InWindow == queued - acknowledged <= Window
Nonnegative == acknowledged <= queued
====
