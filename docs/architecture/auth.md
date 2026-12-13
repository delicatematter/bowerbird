# Auth

### Every signed-in caller may call every operation
**Chose:** no roles or scopes; a User or Token caller can do anything, including adding users, except change another user's password (below).
**Over:** per-operation permissions.
**Because:** #159 9.3, and a homelab is small: one operator and their agents.
**Revisit if:** a less trusted person or agent needs access.

### Nothing over HTTP without a sign-in
**Chose:** REST and the Live stream refuse every request without a valid Session or Token, and MCP without a Token, before setup ("set up first") and after ("sign in first"). There is no anonymous Caller and no setting for one. No request is ever `Local`; only tests build it (#530).
**Over:** anonymous access on loopback until the first user, or behind an SSO proxy (the removed `auth.allow_anonymous`).
**Because:** the project wants nobody anonymous.
**Revisit if:** a proxy's identity should become the Caller.

### First run is the one anonymous write
**Chose:** while no user exists, every UI address is the setup page, and `POST /auth/setup` (email and password; the display name defaults to the email's local part) creates the first user and signs them in. It is the only anonymous write besides sign-in, and refuses once any user exists. Setup shows again whenever no user is left, after a wipe or removing the last one.
**Over:** a one-time code printed to the log, or refusing a non-loopback address until a user exists.
**Because:** the project asked for the simple path (#351) and the service is not exposed to the internet. Invariant 3 still holds for everything else: every operation, the Live stream and MCP refuse anonymous calls while setup shows. `serve` warns when it starts that way off loopback.
**Revisit if:** an instance is reachable by people the operator does not trust.

### Setup sets up no sign-in method
**Chose:** the setup page offers the methods `auth` already turns on: email and password, and the OIDC button when `auth.oidc` is set. OIDC stays in the settings file.
**Over:** typing a provider's settings into the setup page.
**Because:** settings are read at start and hold secrets only as `{env}` or `{file}` references; no operation writes them.
**Revisit if:** settings become writable through an operation.

### Onboarding comes after Setup
**Chose:** once signed in, a person whose Library has no Root lands on `/start` (Onboarding): add media paths, import from Radarr and Sonarr, then time the first scan. Unfinished means no Root and not skipped (`onboarding_get`); `onboarding_skip` stops the redirect for good, and Settings > Library links back, to the start and to the Import step. Onboarding calls signed-in operations only, no new anonymous route; `ANONYMOUS_PATHS` is unchanged. An agent does the same through `root_add`, `import_run`, then `schedule_set` or `schedule_run` on `library_scan`.
**Over:** media paths on the first-person page, before any sign-in.
**Because:** adding a Root writes Config; only a signed-in caller may (invariant 3). A path is typed, not browsed: a folder picker would list the server's disk to the browser.
**Revisit if:** people mistype paths often; an operation listing folders under an allowed prefix would do.

### No lockouts, recovery, reset or email
**Chose:** any password but an empty one, and nothing else. A signed-in user changes their own password with `user_set`, which ends their Sessions. Nobody resets another's, and no host command, operation or mail resets one: a lost password is lost, and the store is wiped.
**Over:** lockouts, password rules, reset mails.
**Because:** the project's call, as above. Argon2id and the hashing limit below already make guessing slow.
**Revisit if:** sign-in is reachable from the internet.

### Users are emails; the display name comes later
**Chose:** a user is an email, trimmed, lowercased and checked loosely (one `@`, no spaces). The display name is chosen at the first sign-in, when the UI asks for it, and changed with `user_set`.
**Over:** usernames; the OIDC `sub` claim as identity.
**Because:** #159 9.2. One key for both methods lets the same person sign in either way.
**Revisit if:** a provider gives users no stable verified email.

### OIDC adds its users, by verified email
**Chose:** an OIDC sign-in needs `email` with `email_verified: true`. It signs in the user with that email, adding them if missing with the `name` claim as display name. `auth.oidc.allowed_domains` limits which emails may.
**Over:** linking each `sub` to a user by hand first.
**Because:** the project wants OIDC users added automatically. The cost: with a public provider such as Google and no allowed domains, anyone with an account gets in; the provider's own access policy, or `allowed_domains`, is the gate.
**Revisit if:** a public provider is used without `allowed_domains`.

### Tokens are JWTs with a record
**Chose:** a Token is a JWT under the Signing key, as a Session is, plus a `token` row (id, user, name, made, ends). A Token is live while its row is: Revoke deletes the row, and so does removing its user. Expired rows go when the next Token is made.
**Over:** an opaque value stored hashed; a JWT with no row, revoked through `revoked_session`.
**Because:** the project's call (#521). Without a row nothing could list Tokens, and with one a second revocation list would only repeat it. The check costs one indexed lookup per request, as a Session's does.
**Revisit if:** Tokens must be listed without the store.

### OIDC by hand, RS256 on aws-lc-rs
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). The ID token must be RS256, signed by a key from the provider's `jwks_uri`, fetched at each sign-in; then issuer, audience, `azp`, expiry and nonce are checked. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate; trusting TLS to the token endpoint instead of the signature (OIDC Core 3.1.3.7 allows it).
**Because:** the project asked for the signature check. RS256 is the one algorithm every provider must offer, Google's included. `aws-lc-rs` is already linked as rustls's provider, so verifying adds no crate; a JOSE crate would bring algorithm choice and a second crypto stack.
**Revisit if:** a provider signs only with ES256 or EdDSA, or needs `private_key_jwt`.

### OIDC on its own reqwest client
**Chose:** a client from `bowerbird_http::client_builder` with a 15 s timeout, also for MCP login's client documents.
**Over:** the shared `HttpClient`.
**Because:** a person waiting to sign in should not queue behind the per-host interval.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and verify.
**Over:** one blocking task per request.
**Because:** sign-in is unauthenticated and each verify holds 19 MiB and a blocking thread. A burst would exhaust memory and starve the store, which runs on the same blocking pool. Excess sign-ins wait in async instead.
**Revisit if:** sign-ins queue noticeably with several real users.

### Sign-in is plain routes; the UI draws the pages
**Chose:** `/auth/session`, `/auth/setup`, `/auth/sign-in`, `/auth/sign-out`, the OIDC redirects, and MCP login's metadata, `/auth/authorize`, `/auth/consent` and `/auth/token`, outside the auth layer; the UI's files are served to anyone, and the app shows setup, sign-in or the display-name prompt from `/auth/session`.
**Over:** operations for them, or server-rendered pages.
**Because:** they must work without a Caller, and OIDC needs browser redirects, which no operation can answer. The files hold no data.

### Sessions are JWTs in local storage
**Chose:** sign-in answers a JWT; the UI keeps it under one local-storage key and sends it as `Authorization: Bearer`, as agents send Tokens. Every request checks its signature, its expiry and the revocation list. No cookie is set anywhere.
**Over:** a random value in an HttpOnly cookie, stored hashed.
**Because:** the project's call (#417). Its costs: a script running in the page can read the Session; nothing but the revocation list ends one before it expires.
**Revisit if:** the UI ever renders content it did not write, such as HTML from a metadata source.

### HS256 by hand on `hmac` and `sha2`
**Chose:** one 256-bit key, HMAC-SHA256 over the compact form, about 40 lines. The verifier accepts exactly the header `{"alg":"HS256","typ":"JWT"}`, compared byte for byte before the payload is read, and checks the signature in constant time. A Session's claims are `sub`, `jti` (a Session id), `iat`, `exp`; a Token's add `iss` (`public_url`) and `aud` (its MCP endpoint), and its `jti` is a Token id. Unknown claims are refused, so neither reads as the other, and a Token must name this `public_url`.
**Over:** a JWT crate.
**Because:** only Bowerbird mints and verifies, so a shared key is enough, and both crates are already vetted. A crate brings algorithm choice, which is the classic JWT hole, and more for `cargo deny` to vet.
**Revisit if:** something other than Bowerbird must verify a Session or a Token.

### The signing key is a file beside the database
**Chose:** `<database>-session.key`, 32 random bytes, made at the first `serve` start and read at every start. It is written whole, mode 600, under a temporary name and hard-linked into place, which fails if the key exists: a crash leaves no short file, and of two starts at once one key wins. A wrong size or an unreadable file stops the start. No setting names it; only `serve` loads it.
**Over:** a key in settings, or one made at every start; a no-replace rename, which some filesystems lack.
**Because:** a restart must keep everyone signed in, and the file goes wherever the database goes. Deleting it signs everyone out. A link works wherever the Placer places (it falls back to one); a data folder without hard links, such as SMB or exFAT, fails the first start, and SQLite is unsafe there anyway.
**Revisit if:** two instances must accept each other's Sessions.

### Revocation is a query on every request
**Chose:** `revoked_session` holds a signed-out Session's id until its expiry; `user.sessions_ended_through` holds a Session id at a password change, and every Session whose id sorts at or before it is refused. A removed user's Sessions name a user that no longer exists. Sign-in drops the expired rows.
**Over:** a copy in memory; a not-before time.
**Because:** a revocation must outlive a restart, so it is in the store anyway. Ids sort by creation to the millisecond, so a sign-in right after a password change survives it, where `iat` is whole seconds.
**Revisit if:** the query shows in request latency.

### OIDC finishes in the page that started it
**Chose:** `/auth/oidc` answers the provider's URL and an opaque pending value, which the page keeps in session storage. The provider redirects to `/sign-in`, which posts the code, `state` and pending value to `/auth/oidc/callback`; that answers the Session's JWT.
**Over:** the JWT in the URL fragment of the redirect back; the pending value in a cookie.
**Because:** only the tab that started a sign-in holds its pending value, so nobody can sign a visitor in as themselves, and the JWT never appears in a URL or the browser's history.
**Revisit if:** a provider cannot redirect to a page that runs script.

### Setup refuses a body that is not JSON
**Chose:** `/auth/setup` and the other sign-in routes refuse any body that is not `application/json`.
**Over:** taking any body.
**Because:** setup is the one anonymous write. A JSON body forces a CORS preflight, so a page a LAN user visits cannot claim a fresh instance. Sign-in shares the parser; with no cookie, it has nothing else to guard.

### The Live stream is a streamed fetch
**Chose:** the UI reads `/api/v1/live` with `fetch` and parses the server-sent events itself; the SharedWorker gets the Session from the tab that joins.
**Over:** `EventSource`; the Session in the query string.
**Because:** `EventSource` cannot send a header, and a query string lands in logs.

### A request without a Caller fails closed
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a Caller.
**Over:** defaulting to any Caller.
**Because:** a missing Caller is a wiring bug, and guessing one opens everything.

### MCP takes any Host
**Chose:** rmcp's `Host` check off; `serve.mcp_allowed_hosts` is gone.
**Over:** loopback, `public_url`'s host and a list.
**Because:** the check stopped DNS rebinding from riding a browser's Session cookie into MCP. A rebound page has no bearer value to send.
**Revisit if:** a browser ever sends a credential on its own again.

### MCP login: Bowerbird is its own authorization server
**Chose:** the 2026-07-28 Authorization spec's required parts: protected resource metadata at `/.well-known/oauth-protected-resource/mcp`, a 401 naming it in `WWW-Authenticate`, authorization server metadata, the authorization code grant with S256 PKCE, `iss` on the redirect back, and `resource` checked when sent. The person signs in on the UI's `/authorize` page with a password or OIDC, then allows or denies the agent there. Only a Session can consent, and MCP takes only a Token.
**Over:** a Token made on a page; refresh tokens; scopes.
**Because:** the project's call (#521): agents log in like people, every `auth.token_days` (90). When a Token ends the client gets the 401 again and repeats the flow, so there is nothing to refresh. Every caller may call everything, so there is no scope to ask for.
**Revisit if:** an agent needs less than everything.

### Agents named by Client ID Metadata Documents alone
**Chose:** `client_id` is the https address of the agent's metadata document, fetched (5 KiB at most) at each authorization; `client_name` names the Token, and `redirect_uri` must be in `redirect_uris`, exactly, except a loopback address may use any port (RFC 8252 7.3). Public clients only. Plain http is accepted for a document on loopback, as for the OIDC issuer.
**Over:** Dynamic Client Registration; caching documents.
**Because:** 2026-07-28 deprecates registration, and Claude Code and the Claude apps both publish documents. With documents there is no client to store. Only a signed-in person's request makes Bowerbird fetch one, which bounds the fetches an outsider could cause; a login every 90 days does not need a cache.
**Revisit if:** a client we need only registers.

### Codes live in memory for a minute
**Chose:** a code is 256 random bits held in memory for 60 seconds, bound to the client, the exact `redirect_uri`, the PKCE challenge and the user; the first redemption, right or wrong, uses it up. A bad authorization request is shown on the page rather than redirected with an error.
**Over:** codes in the store; OAuth's error redirect.
**Because:** a restart mid-login only makes the agent start again. Showing the error never sends the browser to an address that failed the check.
**Revisit if:** two instances serve one `public_url`.

### MCP login needs `public_url`
**Chose:** without `auth.public_url` there is no metadata, MCP answers a bare 401, and no Token can be made or read.
**Over:** deriving addresses from the request's `Host`.
**Because:** the issuer and resource must be stable and absolute, and `Host` is the client's to choose.
**Revisit if:** operators often leave it unset.

