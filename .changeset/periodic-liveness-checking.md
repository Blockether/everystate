---
"everystate": patch
---

Temporal properties are now also checked during the search, as TLC does by default, so a liveness violation near the initial states of a large model stops the run in seconds instead of after the whole state graph is built. `-lncheck final` keeps the check at the end only and `-lncheck off` skips it, as in TLC; the checks happen at fixed state counts (65536 expanded states, then every fourfold growth), so results do not depend on timing or on `-workers`.
