---
"everystate": patch
---

Two operators with nothing to say which binds tighter are a parse error, as in every version of TLC: `a \cup b \cap c`, `A /\ B \/ C` written on one line, `a = b = c`, `[]x'`. everystate accepted these and grouped them left to right; now it reports TLC's "Precedence conflict", so write the parentheses. The message names the operators as SANY does (`\union`, `\leq`, `-.`). The README says which TLC everystate follows.
