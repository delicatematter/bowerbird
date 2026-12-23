# Let's Encrypt

How Bowerbird gets and renews its own HTTPS certificate, for an install with a public DNS name and no proxy in front. Read it before you change the listener or the `certificate` Schedule. Let's Encrypt allows few failed checks, so a mistake in the retries can lock a name out.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/lets-encrypt-dark.svg">
  <img src="../diagrams/lets-encrypt-light.svg" alt="The certificate Schedule asks when no certificate is served or a third of its life is left, unless a failure's back-off still runs. Let's Encrypt checks the name on port 443. Success stores the certificate; failure stores a longer back-off. On the same port, the first byte tells plain HTTP from TLS, and a TLS hello for the check gets the challenge certificate. Plain HTTP is redirected to HTTPS once there is a certificate.">
</picture>

`server.lets_encrypt.enabled` turns it on. With none stored, it is on while `server.lets_encrypt_email` is set, since an older build stored the email alone. On, it needs the email, and `server.public_url` must be `https://` with a DNS name. Port 443 of that name must reach `server.listen`.

### The check is answered on Bowerbird's own port
**Chose:** TLS-ALPN-01, answered on `server.listen`. The listener reads each connection's first byte. A TLS hello is served TLS, and anything else is plain HTTP. A hello that offers `acme-tls/1` gets the challenge certificate and is then closed.
**Over:** HTTP-01, which also needs port 80; DNS-01, which needs a DNS provider's API and its credentials.
**Because:** it takes one port, one listener and no provider.
**Revisit if:** someone cannot forward 443 to `server.listen`, or wants a wildcard name. Both need DNS-01.

### Plain HTTP is only redirected, once there is a certificate
**Chose:** while a certificate for the DNS name is served, every plain HTTP request gets a 307 to the same path at `server.public_url`. Until then plain HTTP is served.
**Over:** serving both (the first build); a 308; the redirect from the moment the switch is on.
**Because:** a password or Token sent over plain HTTP can be read on the way. Browsers keep a 308, which would shut people out after the switch goes off. Before the first certificate HTTPS answers nobody, so a redirect would hide why it failed. The check needs no plain HTTP.

### A failure waits longer each time, across restarts
**Chose:** the last failure is a row, `lets_encrypt_failure`, until a request succeeds. The next timed run waits 1 hour, doubling up to 24. Only a person's Run now skips the wait.
**Over:** the wait in memory; a restart or the switch skipping it.
**Because:** Let's Encrypt allows 5 failed checks of a name an hour. A restart loop that asked each time would lock the name out.

### The certificate is a Secret, its state is on `system_info`
**Chose:** the account key and the certificate are Secrets. The page reads their state from `system_info.certificate`.
**Over:** the state on `settings_get`.
**Because:** `settings_get` belongs to the general settings crate, which knows nothing of certificates.

### `instant-acme`, through our own `reqwest`
**Chose:** `instant-acme` without its default features, with `aws-lc-rs`. Its requests go through an `HttpClient` that wraps `bowerbird_http`'s `reqwest`.
**Over:** its default `hyper-rustls` client; writing ACME (JWS, nonces, polling) by hand.
**Because:** there is then no second HTTP and TLS client.
**Revisit if:** it drops the `HttpClient` trait.

### Tests use a stand-in, and no start input names another server ([#2859](https://github.com/delicatematter/bowerbird/issues/2859))
**Chose:** tests run against a stand-in for Let's Encrypt in the code. No flag or setting names another ACME directory or a root to trust.
**Over:** a start input that points at Pebble or Let's Encrypt's staging server.
**Because:** everyone who runs Bowerbird would see that input. One check by hand against Pebble found two faults, and both are now tests on the stand-in.
**Watch for:** nobody has tried a public name on port 443 against Let's Encrypt itself. It may refuse something that Pebble accepts.
