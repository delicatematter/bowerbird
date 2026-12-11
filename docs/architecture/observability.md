# Observability

### Measure and log at the Registry
**Chose:** operation counters, durations and failure logs in `Registry::call`; HTTP request counters in one middleware around the whole router.
**Over:** per-surface instrumentation.
**Because:** every surface dispatches through the Registry, so one place covers REST, MCP and the CLI and none can drift. Labels are the registered operation name, the error kind, the HTTP method (unknown methods fold into `other`) and status: all bounded. Never the request path or an unknown operation name, which callers choose.
**Revisit if:** a surface needs a metric the Registry cannot see.

### Only our faults become error reports
**Chose:** `internal` and `unavailable` failures log at error, which Sentry turns into an error report; every other kind logs at warn and rides along as a breadcrumb.
**Over:** reporting every failed operation.
**Because:** an invalid input or a missing row is the caller's mistake; reporting it would bury real faults.
**Revisit if:** a kind like `conflict` starts hiding our own bugs.

### Sentry transport on a plain reqwest client
**Chose:** `sentry` without default features, its reqwest transport with `rustls`, on a client from `bowerbird_http::client_builder` for the compiled-in roots ([build.md](build.md#tls-roots-compiled-in)).
**Over:** sentry's default transport, and the shared `HttpClient`.
**Because:** the default links native-tls (hard rule 1, banned in `deny.toml`). The transport wants a bare `reqwest::Client`, and error reports should not wait behind the per-host rate limit.
**Revisit if:** error reports need the HTTP client's timeouts or settings.

### Probes are routes, not operations
**Chose:** `/livez` and `/health` as plain routes outside auth, beside `/metrics`. `/health` answers a bare 503 when the store does not; `/livez` fails once the store is poisoned, since only a restart clears that.
**Over:** a `health` operation.
**Because:** a probe needs a status code and no credentials; an operation answers through the error envelope, needs a Caller, and would add a CLI and MCP tool that `system_info` already covers.
**Revisit if:** an agent needs health detail beyond the status code.
