# Auth

### Every signed-in caller may call every operation
**Chose:** no roles or scopes; a User caller and the Local caller can do anything, including adding users and resetting another's password.
**Over:** per-operation permissions.
**Because:** invariant 17, and a homelab is small: one operator and their agents.
**Revisit if:** a less trusted person or agent needs access.

### Nothing over HTTP without a sign-in; the Local caller stays
**Chose:** REST and MCP refuse every request without a valid Session or Token, before setup ("set up first") and after ("sign in first"). There is no anonymous Caller and no setting for one. The CLI and MCP over stdio run as `Local`; the CLI's `--server` sends `BOWERBIRD_TOKEN`.
**Over:** anonymous access on loopback until the first user, or behind an SSO proxy (the removed `auth.allow_anonymous`).
**Because:** the project wants nobody anonymous. `Local` gives nothing new: whoever runs the binary on the host already reads the store and the settings file.
**Revisit if:** a proxy's identity should become the Caller.

### First boot shows setup to whoever opens it
**Chose:** with no user and no OIDC, only `POST /auth/setup` works; it creates the first user (email, display name, password) and signs them in, once. With OIDC configured there is no setup step: the first OIDC sign-in is the first user. `serve` binds any address in either state. Once a user exists a process never goes back to setup, even if the last user is removed.
**Over:** a setup code printed to the log, or refusing a non-loopback address until a user exists.
**Because:** a product decision. The one-way latch means removing users never reopens a running server; a restart with no user does, and `serve` warns when it starts that way off loopback.
**Revisit if:** an instance is reachable by people the operator does not trust.

### No lockouts, recovery or email
**Chose:** a minimum password length (8) and nothing else. A forgotten password is reset on the host: `bowerbird user-set --email <email> --password-stdin`, which also ends that user's Sessions.
**Over:** lockouts, password rules, reset mails.
**Because:** the project's call, as above. Argon2id and the hashing limit below already make guessing slow.
**Revisit if:** sign-in is reachable from the internet.

### Users are emails; the display name comes later
**Chose:** a user is an email, trimmed, lowercased and checked loosely (one `@`, no spaces). The display name is chosen at the first sign-in, when the UI asks for it, and changed with `user_set`.
**Over:** usernames; the OIDC `sub` claim as identity.
**Because:** invariant 17. One key for both methods lets the same person sign in either way.
**Revisit if:** a provider gives users no stable verified email.

### OIDC adds its users, by verified email
**Chose:** an OIDC sign-in needs `email` with `email_verified: true`. It signs in the user with that email, adding them if missing. `auth.oidc.allowed_domains` limits which emails may.
**Over:** linking each `sub` to a user by hand first.
**Because:** the project wants OIDC users added automatically. The cost: with a public provider such as Google and no allowed domains, anyone with an account gets in; the provider's own access policy, or `allowed_domains`, is the gate.
**Revisit if:** a public provider is used without `allowed_domains`.

### Tokens and Sessions stored as SHA-256
**Chose:** 256 random bits per value, stored as SHA-256. Argon2id only for passwords.
**Over:** Argon2 for Tokens too.
**Because:** a slow hash defends guessable secrets; a random 256-bit value is not guessable, and verifying runs on every request.

### Test setups seed a user from settings
**Chose:** `auth.seed` makes sure of one user, their password and a Token named `seed` at every `serve` start, with the values as `{env}` or `{file}` references.
**Over:** a CLI step before `serve`, or `token_add` taking a chosen value.
**Because:** the playground image has no shell to run a step in, and its Token must be a known test value. A reference keeps settings free of secrets, and no operation ever accepts a Token's value.
**Revisit if:** a test needs more than one seeded user.

### OIDC by hand, ID token unsigned
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). We read the ID token's claims without checking its signature, then check issuer, audience, `azp`, expiry and nonce. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate.
**Because:** OIDC Core 3.1.3.7 lets a client skip the signature when it gets the ID token straight from the token endpoint over TLS. That leaves about 200 lines, with no second HTTP stack and no JOSE crypto for `cargo deny` to vet.
**Revisit if:** a provider needs `private_key_jwt`, or ID tokens arrive any other way.

### OIDC on its own reqwest client
**Chose:** a client from `bowerbird_http::client_builder` with a 15 s timeout.
**Over:** the shared `HttpClient`.
**Because:** a person waiting to sign in should not queue behind the per-host interval.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and verify.
**Over:** one blocking task per request.
**Because:** sign-in is unauthenticated and each verify holds 19 MiB and a blocking thread. A burst would exhaust memory and starve the store, which runs on the same blocking pool. Excess sign-ins wait in async instead.
**Revisit if:** sign-ins queue noticeably with several real users.

### Sign-in is plain routes; the UI draws the pages
**Chose:** `/auth/session`, `/auth/setup`, `/auth/sign-in`, `/auth/sign-out` and the OIDC redirects, outside the auth layer; the UI's files are served to anyone, and the app shows setup, sign-in or the display-name prompt from `/auth/session`.
**Over:** operations for them, or server-rendered pages.
**Because:** they must work without a Caller and set cookies, which no operation can. The files hold no data.

### Cookies are SameSite=Lax, with no CSRF token
**Chose:** HttpOnly, `SameSite=Lax` cookies; `Secure` when `auth.public_url` is https.
**Over:** `Strict`, or CSRF tokens.
**Because:** Lax stops cross-site POSTs, which covers every operation call. `/auth/setup` and `/auth/sign-in` need no cookie, so they refuse any body that is not `application/json`: that forces a CORS preflight, so no other site can set up a fresh instance or sign a visitor in as someone else. `Strict` would drop the OIDC cookie when the provider redirects back.
**Revisit if:** something changes state on a GET, or Bowerbird shares a site with untrusted subdomains.

### A request without a Caller fails closed
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a Caller.
**Over:** defaulting to any Caller.
**Because:** a missing Caller is a wiring bug, and guessing one opens everything.

### MCP accepts loopback, `public_url`'s host and a list
**Chose:** rmcp's `Host` check stays on, allowing loopback, the host of `auth.public_url` and `serve.mcp_allowed_hosts`.
**Over:** turning the check off, as REST has none.
**Because:** it stops DNS rebinding from riding a browser's Session cookie into MCP, at the cost of listing the extra names MCP is reached by.
