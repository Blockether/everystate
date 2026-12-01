---
"everystate": patch
---

`conform` reads trace JSON as RFC 8259 defines it. A number is matched by its exact value: `9007199254740993.0` no longer matches 9007199254740992, and `1e-1000` no longer matches 0. `00`, `0.` and a raw control character in a string are trace errors. A line with `params` but without `action` is a trace error also when it has no `state`, instead of an ignored line. In the Python binding, `failed_line` is set also for a trace error that the report gives only as `line`.
