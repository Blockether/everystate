---
"everystate": patch
---

In the Python binding, a parallel check no longer waits forever when a worker thread panics. A panic while the workers load the specification turns the parallel search off, and the check goes on with one thread. A panic during the search stops the check with an error that gives the panic message.
