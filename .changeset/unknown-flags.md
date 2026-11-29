---
"everystate": patch
---

An option that is not one of TLC's is now an error (`Error: unrecognized option`), as in TLC, instead of being dropped. TLC options that would change the result and are not implemented (`-continue`, `-difftrace`, `-dfid`, `-recover`, `-dumpTrace`, `-loadTrace`, `-view`, `-inv`, `-invlevel`, `-postCondition`) print a warning saying so (#4).
