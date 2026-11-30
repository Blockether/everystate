---
"everystate": patch
---

The SVG module's `SVGElemToString`, `NodeOfRingNetwork` and `PointOnLine` are implemented as TLC's Java overrides are (they returned placeholder values), and `TLCGet("level")` in an `ALIAS` is the position of the state in the trace, so an animation spec writes one frame per state: the Tower of Hanoi animation writes the same eight SVG files as TLC. `NodesOfDirectedMultiGraph` and `GraphViz!DotDiGraph` are still not implemented.
