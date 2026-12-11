# Auth

### Every signed-in caller may call every operation
**Chose:** no roles or scopes; a User caller and the Local caller can do anything. Only user and API token operations refuse `Anonymous`.
**Over:** per-operation permissions now.
**Because:** a homelab has one operator and their agents. Roles need a policy model nobody has asked for yet.
**Revisit if:** a second person or a less trusted agent needs access.

### No credentials means Anonymous until anyone can sign in, or under auth.allow_anonymous
**Chose:** while no user exists and OIDC is off, HTTP callers without credentials are `Anonymous` and `serve` refuses a non-loopback address. Once a user is seen, a process never goes back, even if the last user is removed. `auth.allow_anonymous`, off by default, makes callers without credentials `Anonymous` whether or not users exist, lets `serve` bind any address, and warns at start.
**Over:** requiring sign-in from the first start; trusting a proxy's identity headers; the setting lasting only until the first user.
**Because:** a fresh install on loopback has the same reach as the CLI, and the first user comes from the CLI anyway. The one-way latch means removing users can never reopen a running server. The opt-out covers a deployment behind an SSO proxy, or agents on a trusted host calling without a token. Creating the first user is the only way to mint an API token, so a setting that ended there would lock those agents out the moment someone did. It says nothing about who the caller is, so the proxy must not be bypassable; user and API token operations still refuse `Anonymous`.
**Revisit if:** a proxy's identity should become the Caller instead of `Anonymous`.

### API tokens and sessions stored as SHA-256
**Chose:** 256 random bits per token, stored as SHA-256. Argon2id only for passwords.
**Over:** Argon2 for tokens too.
**Because:** a slow hash defends guessable secrets; a random 256-bit token is not guessable, and verifying runs on every request.

### OIDC by hand, ID token unsigned
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). We read the ID token's claims without checking its signature, then check issuer, audience, `azp`, expiry and nonce. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate.
**Because:** OIDC Core 3.1.3.7 lets a client skip the signature when it gets the ID token straight from the token endpoint over TLS. That leaves about 200 lines, with no second HTTP stack and no JOSE crypto for `cargo deny` to vet.
**Revisit if:** a provider needs `private_key_jwt`, or ID tokens arrive any other way.

### OIDC on its own reqwest client
**Chose:** a client from `bowerbird_http::client_builder` with a 15 s timeout.
**Over:** the shared `HttpClient`.
**Because:** a person waiting to sign in should not queue behind the per-host rate limit.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and verify.
**Over:** one blocking task per request.
**Because:** `/login` is unauthenticated and each verify holds 19 MiB and a blocking thread. A burst would exhaust memory and starve the store, which runs on the same blocking pool. Excess sign-ins wait in async instead.
**Revisit if:** sign-ins queue noticeably with several real users.

### OIDC subjects are linked, never auto-created
**Chose:** an OIDC sign-in succeeds only when `user.oidc_subject` matches its `sub`. Otherwise the page shows the `sub` and the `user-add` command that links it.
**Over:** creating a user on first sign-in.
**Because:** with a public provider such as Google, anyone with an account would get in.

### Cookies are SameSite=Lax, with no CSRF token
**Chose:** HttpOnly, `SameSite=Lax` cookies; `Secure` when `auth.public_url` is https.
**Over:** `Strict`, or CSRF tokens.
**Because:** Lax stops cross-site POSTs, which covers every operation call. `Strict` would drop the OIDC cookie when the provider redirects back.
**Revisit if:** something changes state on a GET, or Bowerbird shares a site with untrusted subdomains.

### A request without a Caller fails closed
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a Caller.
**Over:** defaulting to `Anonymous`.
**Because:** a missing Caller is a wiring bug, and guessing one opens everything.

### MCP accepts loopback, `public_url`'s host and a list
**Chose:** rmcp's `Host` check stays on, allowing loopback, the host of `auth.public_url` and `serve.mcp_allowed_hosts`.
**Over:** turning the check off, as REST has none.
**Because:** it stops DNS rebinding from reaching a loopback server that is still `Anonymous`. Behind auth it buys little, so an operator only has to list the extra names MCP is reached by.
