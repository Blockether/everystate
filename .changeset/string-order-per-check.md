---
"everystate": patch
---

In the Python binding, each check orders its strings as in a new process. Before, a check inherited the string order of the checks before it in the same process, so `CHOOSE` and the order of values could differ from TLC and a verdict could change. A parallel run now also waits for its workers to end before it returns.
