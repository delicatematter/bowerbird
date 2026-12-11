# Script

### One entry function per call, no top-level code
**Chose:** a caller names a Script function that takes one input and returns one value; top-level statements, `const` included, never run.
**Over:** running the whole Script with variables pushed into its scope.
**Because:** input and output become typed at the boundary (serde both ways), a Script can hold several entry points, and nothing runs on load that the limits would have to cover.
**Revisit if:** Scripts need shared setup that is too costly to repeat per call.

### Wall time checked between operations
**Chose:** a per-call deadline read every 1024 Rhai operations.
**Over:** a watchdog thread, or no wall-time limit.
**Because:** Rhai can only stop a Script from its progress callback, and reading the clock on every operation costs more than the operation.
**Revisit if:** a host function can block: the deadline cannot interrupt it, so it needs its own timeout.
