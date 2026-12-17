# Test fixtures

Synthetic and hand-written. Every id and name is made up.

The stand-in upstreams in `tests/common` serve these files as they are. `echo.json` gets the
request's query and `Authorization` value appended, the way an upstream error might repeat the
request it was called with.
