---
"everystate": patch
---

`IOUtils!IOSerialize` and `IODeserialize` accept `TRUE` for compression: gzip files, such as the trace files TLC writes, are read, and written in a form TLC and gzip read. No new dependency.
