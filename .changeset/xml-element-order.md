---
"everystate": patch
---

The `tla2sany.xml.XMLExporter` stand-in writes `<level>` before `<uniquename>`, as SANY does, so readers that take the elements in document order find the levels (#5).
