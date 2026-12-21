# Let's Encrypt


### TLS-ALPN-01 on Bowerbird's own port
**Chose:** TLS-ALPN-01, answered by the listener on `server.listen`. The listener reads each connection's first byte: a TLS hello is served TLS, anything else plain HTTP as before. A hello offering `acme-tls/1` gets the challenge certificate and is then closed.
**Over:** HTTP-01, which needs port 80 as well as the HTTPS port; DNS-01, which needs a DNS provider's API and its credentials.
**Because:** one port, no second listener and no provider. Plain HTTP keeps working on the same port, so turning it on locks nobody out.
**Revisit if:** someone cannot forward 443 to `server.listen`, or wants a wildcard name. Either needs DNS-01.

### `instant-acme`, through our `reqwest`
**Chose:** `instant-acme` with `default-features = false` and its `aws-lc-rs` feature. Requests go through an `HttpClient` that wraps `bowerbird_http`'s `reqwest`.
**Over:** its default `hyper-rustls` client; writing ACME (JWS, nonces, polling) by hand.
**Because:** no second HTTP and TLS client. The lock gains only the crate and a second `base64`.
**Revisit if:** it drops the `HttpClient` trait.

### Failures in the store, the state on `system_info`
**Chose:** the last failure is a row, `lets_encrypt_failure`, until a request succeeds. A timed run waits out its back-off: 1 hour, doubling to 24. Only a person's Run now skips it. The account key and the certificate are Secrets. The page reads `system_info.certificate`.
**Over:** the back-off in memory; a restart or the switch skipping it.
**Because:** Let's Encrypt allows 5 failed validations per name an hour. A restart loop that asked each time would lock the name out. `settings_get` belongs to the generic settings crate, which knows nothing of certificates.
**Revisit if:** another area wants per-setting state on `settings_get`.

### The stand-in is the test seam ([#2859](https://github.com/delicatematter/bowerbird/issues/2859))
**Chose:** tests run against the in-code stand-in. No start input names another ACME directory or root to trust.
**Over:** a start input pointing at Pebble or Let's Encrypt staging.
**Because:** an operator would meet it. A one-off hand check against Pebble found two faults; both are now stand-in tests.
**Revisit if:** a public name on port 443 against Let's Encrypt itself, never tried, refuses something Pebble accepts.
