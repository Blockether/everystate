---
"everystate": patch
---

`everystate java -version` (and `--version`) prints a version line and exits 0, as tools that probe for Java expect, instead of failing with "unsupported main class".
