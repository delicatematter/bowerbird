# Auth

### Every signed-in caller may call every operation
**Chose:** no roles or scopes; a User or Token caller can do anything, except change another user's password (below) and manage users (next).
**Over:** per-operation permissions.
**Because:** BEHAVIORS.md 9.3, and a homelab is small: one operator and their agents.
**Revisit if:** a less trusted person or agent needs access.

### User management needs a Session
**Chose:** `user_add`, `user_remove` and a password change need a person's Session; a Token is refused. Only a Session consents to a new Token. A Token's save that changes `auth.oidc` or `auth.password` is refused too: the provider vouches for who signs in, so naming it manages users.
**Over:** a Token calling them like any operation.
**Because:** a Token could add a user, sign in as it and remove the owner, and with no reset that means a wipe (#856).
**Revisit if:** an agent must onboard people.

### Nothing over HTTP without a sign-in
**Chose:** REST and the Live stream refuse every request without a valid Session or Token, and MCP without a Token, before setup ("set up first") and after ("sign in first"). There is no anonymous Caller and no setting for one.
**Over:** anonymous access on loopback until the first user, or behind an SSO proxy.
**Because:** the project wants nobody anonymous.
**Revisit if:** a proxy's identity should become the Caller.

### A request has 75 seconds to arrive
**Chose:** `serve` runs hyper itself (`http_server.rs`), with 75 seconds for a request's head, idle time included, and 75 more for its whole body. Answers have no limit until Bowerbird stops: requests then in flight get 30 seconds.
**Over:** `axum::serve`, which sets no timer; a limit on open connections.
**Because:** a request sent halfway held its connection until the client left, and anyone may open one. A limit for each part of a body let a slow sender hold it, and a restart, for hours. Over a minute, so a client calling each minute keeps its connection.
**Revisit if:** many slow connections at once still exhaust the server.

### First run is the one anonymous write
**Chose:** while no user exists, every UI address is the setup page, and `POST /auth/setup` (email and password; the display name defaults to the email's local part) creates the first user and signs them in. It is the only anonymous write besides sign-in, and refuses once any user exists. Setup shows again after a wipe. Setup assumes an environment nobody else can reach; nothing defends the setup step.
**Over:** a one-time code printed to the log, or refusing a non-loopback address until a user exists.
**Because:** the project asked for the simple path (#351) and the service is not exposed to the internet. Invariant 3 still holds for everything else: every operation, the Live stream and MCP refuse anonymous calls while setup shows. `serve` warns when it starts that way off loopback.
**Revisit if:** an instance is reachable by people the operator does not trust.

### Setup sets up no sign-in method
**Chose:** the setup page offers email and password, and the OIDC button while OIDC is on; only the button while `auth.password.enabled` is off. OIDC is set afterward, on Settings > Sign-in and Tokens.
**Over:** typing a provider's settings into the setup page.
**Because:** setup assumes an environment nobody else can reach, so it asks for the least.

### OIDC and Let's Encrypt need `server.public_url`
**Chose:** `password_sign_in::joint_check` refuses a save with `auth.oidc.enabled` on and no `server.public_url`, and `Auth::new` refuses the start, so the page, `settings_save` and the settings file are refused alike. `auth.oidc` and `server.public_url` are `RESTART` keys, not `PINNED`: the page sets both, and the environment still pins what it sets but the client secret, which it never sets. Let's Encrypt needs it the same way, and a refusal at `server.public_url` names which is on. Settings > Advanced draws it as a plain field under Server; OIDC shows its `Redirect URL`, `server.public_url` plus `/sign-in`.
**Over:** a check only at start; keeping both pinned to the file; a switch before the address, which said nothing the empty field does not.
**Because:** the project's call (#2681). The provider must be told the redirect address, and one that fails only at start leaves a saved setting that stops the next start.

### Password sign-in can be turned off
**Chose:** `auth.password.enabled`, on by default and read live. Off, no password signs in or is set; stored passwords, Sessions and Tokens stay. `AuthSettings::validate` refuses it off without OIDC on, by every way it is set. A save turns it off only from a Session made by OIDC (its JWT's `by_oidc`; one without counts as password), never from a password Session or a Token; `auth.oidc.enabled` goes off only from a password Session. The settings file and the environment set either, unchecked for who signed in. While OIDC runs and it is on, one `password_sign_in` Warning suggests turning it off.
**Over:** a `credential` column saying how a Session was made; a host command to turn the password back on.
**Because:** a product decision. A leaked password is otherwise a way in for good. Only a Session OIDC made proves it signs this person in. The claim lives in the signed JWT, so the store's tables stay as they are. The way back in when the provider is gone is whoever runs the host: set it on in the file or the environment and restart. No lockout, reset or mail follows (above).
**Revisit if:** the host's operator is not the instance's.

### Only a person changes who signs in, or where
**Chose:** `password_sign_in::joint_check` refuses a Token's save of any `auth` key, a Secret under `auth.`, `server.public_url` and `server.lets_encrypt_email`. `token_remove` and managing users refuse a Token too.
**Over:** the OIDC and password keys alone.
**Because:** a product decision. `token_lifetime` decides how long an agent stays let in. The address and its certificate decide where a person types their password and where the OIDC provider sends them. A stolen or misled Token must not outlast its removal. `server.metrics`, `mode` and `log_level` let nobody in, so agents keep them. No save changes `server.listen`.
**Revisit if:** an agent has to set up an instance by itself.

### Onboarding comes after Setup
**Chose:** once signed in, a person whose Library has no Media path lands on `/start` (Onboarding): add media paths, answer which Profiles take the resolution below, add a Tracker, import from Radarr and Sonarr, set the download client, time the first scan, then connect an agent (the MCP address and the Token count; a Token comes only from MCP login). The Media paths step is Settings > Storage's list and Add dialog. The Tracker step is the Site part of Settings > Trackers' add page. Import names its keys `url` and `api_key`, as Connections does. The download client step is Settings > Downloads' `qbittorrent.url`, `qbittorrent.username` and `qbittorrent.password` under that page's head and Test. Unfinished means no Media path and not skipped (`onboarding_get`, which also counts the Trackers that load); `onboarding_skip` stops the redirect for good, is refused while the Library has no Media path (#2024), and is called only by the last step's Skip (a step's Skip goes on to the next, #2205; the Media paths step has none), and Settings > Storage links back, to the start and to the Import step. Onboarding calls signed-in operations only, no new anonymous route; `ANONYMOUS_PATHS` is unchanged. An agent does the same through `settings_save` (the Library item's `media_paths`), `onboarding_profiles`, `settings_save` (a `tracker` item and its Secrets), `import_run`, `settings_save` of `qbittorrent.url`, `qbittorrent.username` and `qbittorrent.password` with its Secret, then `schedule_set` or `schedule_run` on `library_scan`.
**Over:** media paths on the first-person page, before any sign-in.
**Because:** adding a Media path writes Config; only a signed-in caller may (invariant 3). A path is typed, not browsed: a folder picker would list the server's disk to the browser.
**Revisit if:** people mistype paths often; an operation listing folders under an allowed prefix would do.

### No lockouts, recovery, reset or email
**Chose:** a new password of at least 10 characters (#2211), with no maximum and no rule on which characters; a stored shorter one still signs in. A signed-in user changes their own password with `user_set`, which ends their Sessions and revokes their Tokens. Nobody resets another's, and no host command, operation or mail resets one: a lost password is lost, and the store is wiped.
**Over:** lockouts, other password rules, reset mails.
**Because:** a product decision; beyond that the operator is trusted. Argon2id, the hashing limit and the sign-in limit below make guessing slow.
**Revisit if:** sign-in is reachable from the internet.

### The last User stays
**Chose:** `user_remove` refuses the last User.
**Over:** letting it go, so setup shows again.
**Because:** with no User, setup is an anonymous write: anyone on the network could take the instance. A wipe still empties it on purpose.
**Revisit if:** an operator needs to hand an instance over without wiping it.

### A new password needs only a Session
**Chose:** `user_set`'s `password` needs a person's Session, no current password. The page's Password row is the shared Secret field; the page signs in again with the new password, since the change ends this Session too.
**Over:** a current-password box beside it, as before #2944.
**Because:** a product decision. A Token still cannot change one (above), and the change ends every Session and Token of the user.
**Revisit if:** a browser left signed in is a real risk; the current password would come back.

### Users are emails; the display name comes later
**Chose:** a user is an email, trimmed, lowercased and checked loosely (one `@`, no spaces). The display name is chosen at the first sign-in, when the UI asks for it, and changed with `user_set`.
**Over:** usernames; the OIDC `sub` claim as identity.
**Because:** BEHAVIORS.md 9.2. One key for both methods lets the same person sign in either way.
**Revisit if:** a provider gives users no stable verified email.

### OIDC adds its users, by verified email
**Chose:** an OIDC sign-in needs `email` with `email_verified: true`. It signs in the user with that email, adding them if missing with the `name` claim as display name. It signs in only an email in `auth.oidc.allowed_emails` or at a domain in `auth.oidc.allowed_domains`. A save that leaves OIDC on with both empty is refused. An older build could store that: it still starts, OIDC then signs nobody in, and one `oidc_allows_no_one` Warning says what to fill in. Adding one logs `user_added`. `user_remove` keeps the email in `removed_user`, and OIDC refuses it until `user_add` adds them. One removed before that table existed is added again.
**Over:** linking each `sub` to a user by hand first; both lists empty meaning anyone; stopping such a start.
**Because:** the project wants OIDC users added automatically. A public provider such as Google vouches for anyone, so Bowerbird must hold the gate.
Without the kept email a removed person was back at their next sign-in.
**Revisit if:** a private provider's users share no domain and are too many to list.

### One table of credentials
**Chose:** every Session and Token is a JWT under the Signing key plus a `credential` row (id, user, kind, a Token's name, added, expires, revoked). It is valid while its row is there, not revoked and not expired: one lookup by id on every request. Sign-out deletes the Session's row, a password change deletes the user's Session rows and revokes their Tokens, removing a user removes all theirs. Revoke marks a Token's row and keeps it, so Activity and `event_list`'s `callers` still name the Token. Retention forgets a Session's row once it expires, a Token's once it expired before the Event log's cutoff.
**Over:** a deny-list of signed-out Sessions plus a per-user cutoff on time-sorted ids, beside a `token` row deleted at Revoke, with a revoked Token's name read back from its Events.
**Because:** the project's call (#521) for Token rows: one mechanism ends both kinds, and the row a list needs is the row that ends it.
**Revisit if:** the lookup shows in request latency.

### OIDC by hand, RS256 on aws-lc-rs
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). The ID token must be RS256, signed by a key from the provider's `jwks_uri`, fetched at each sign-in; then issuer, audience, `azp`, expiry and nonce are checked. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate; trusting TLS to the token endpoint instead of the signature (OIDC Core 3.1.3.7 allows it).
**Because:** the project asked for the signature check. RS256 is the one algorithm every provider must offer, Google's included. `aws-lc-rs` is already linked as rustls's provider, so verifying adds no crate; a JOSE crate would bring algorithm choice and a second crypto stack.
**Revisit if:** a provider signs only with ES256 or EdDSA, or needs `private_key_jwt`.

### The provider's discovery answer is kept an hour
**Chose:** in memory, with the OIDC settings it was read for: a save of them restarts. Starts that come together share one request. A failed one is kept 5 s. A sign-in whose keys or token request fail drops it, so the next asks again; a refused code (400) does not. The keys are read at each sign-in.
**Over:** a request at each start and each finish.
**Because:** anyone may start a sign-in, and a flood of them could get this install limited at the provider. A product decision.
**Revisit if:** a provider moves its endpoints without keeping the old ones an hour.

### OIDC on its own reqwest client
**Chose:** a client from `bowerbird_http::client_builder` with a 15 s timeout, also for MCP login's client documents.
**Over:** the shared `HttpClient`.
**Because:** a person waiting to sign in should wait 15 s at most, not the HTTP settings' timeout.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and verify.
**Over:** one blocking task per request.
**Because:** sign-in is unauthenticated and each verify holds 19 MiB and a blocking thread. A burst would exhaust memory and starve the store, which runs on the same blocking pool. Excess sign-ins wait in async instead.
**Revisit if:** sign-ins queue noticeably with several real users.

### Password sign-in has one limit for everyone
**Chose:** about `auth.password.tries` (10) and `auth.password.hourly_tries` (100) password sign-ins, for the whole instance, in memory and read live. Over either, 429 with the seconds to wait, before the store is read or a password hashed. All attempts count, right or wrong. Each limit refills at an even pace, one each 6 s and one each 36 s. OIDC, setup and Sessions are not limited. A Token cannot change the limits.
**Over:** a limit per address or per account, stored state, growing delays, a lockout; counting wrong attempts only; a count that clears once an hour.
**Because:** a product decision. Counting every attempt needs no result, so a burst cannot slip past while its hashes run. The even refill keeps anyone from locking the operator out for long: once they stop, the next sign-in fits within 36 s, where an hourly count could refuse for most of an hour. Its costs: a first minute lets through up to 20 and a first hour up to 200, and while someone keeps trying, the operator competes with them for each turn. A Session or OIDC still gets in.
**Revisit if:** someone keeps the limit used up on an instance without OIDC.

### Sign-in is plain routes; the UI draws the pages
**Chose:** `/auth/session`, `/auth/setup`, `/auth/sign-in`, `/auth/sign-out`, the OIDC redirects, and MCP login's metadata, `/auth/authorize`, `/auth/consent` and `/auth/token`, outside the auth layer; the UI's files are served to anyone, and the app shows setup, sign-in or the display-name prompt from `/auth/session`.
**Over:** operations for them, or server-rendered pages.
**Because:** they must work without a Caller, and OIDC needs browser redirects, which no operation can answer. The files hold no data.

### Sessions are JWTs in local storage
**Chose:** sign-in answers a JWT; the UI keeps it under one local-storage key and sends it as `Authorization: Bearer`, as agents send Tokens. Every request checks its signature and its row. A sign-in lasts 30 days. No cookie is set anywhere.
**Over:** a random value in an HttpOnly cookie, stored hashed.
**Because:** the project's call (#417). Its cost: an Adapter running in the page can read the Session.
**Revisit if:** the UI ever renders content it did not write, such as HTML from a metadata source.

### HS256 by hand on `hmac` and `sha2`
**Chose:** one 256-bit key, HMAC-SHA256 over the compact form, about 40 lines. The verifier accepts exactly the header `{"alg":"HS256","typ":"JWT"}`, compared byte for byte before the payload is read, and checks the signature in constant time. Every JWT's claims are `sub`, `jti` (a Session or Token id), `aud` (`ui` for a Session, `mcp` for a Token) and `exp`; unknown claims are refused. The row must match `sub` and `aud`, so neither kind reads as the other.
**Over:** a JWT crate.
**Because:** only Bowerbird mints and verifies, so a shared key is enough, and both crates are already vetted. A crate brings algorithm choice, which is the classic JWT hole, and more for `cargo deny` to vet.
**Revisit if:** something other than Bowerbird must verify a Session or a Token.

### The signing key is a Secret
**Chose:** the Secret `auth.session_signing_key`, named in `auth` as every other Secret is under its part, 32 random bytes as base64url, made at the first start and read at every start. `settings_save` and `secret_remove` refuse it. A wrong size stops the start.
**Over:** a file of its own beside the database; a key in settings, or one made at every start.
**Because:** a restart must keep everyone signed in, and the key is then encrypted at rest like every other ([secrets.md](secrets.md)). Deleting it signs everyone out.
**Revisit if:** two instances must accept each other's Sessions.

### OIDC finishes in the page that started it
**Chose:** `/auth/oidc` answers the provider's URL and an opaque pending value, which the page keeps in session storage. The provider redirects to `/sign-in`, which posts the code, `state` and pending value to `/auth/oidc/callback`; that answers the Session's JWT.
**Over:** the JWT in the URL fragment of the redirect back; the pending value in a cookie.
**Because:** only the tab that started a sign-in holds its pending value, so nobody can sign a visitor in as themselves, and the JWT never appears in a URL or the browser's history.
**Revisit if:** a provider cannot redirect to a page that runs script.

### A new password revokes the user's Tokens
**Chose:** a password change revokes every agent's Token of that user, each logged as `token_revoked`; agents log in again.
**Over:** Tokens surviving it, revoked by hand under Account.
**Because:** a person changing a password after a leak expects every way in to end, and a Token minted by whoever had the password is one.
**Revisit if:** routine password changes make re-logging agents a chore.

### Setup refuses a body that is not JSON
**Chose:** `/auth/setup` and the other sign-in routes that take a body answer any other body with 415, and any other method than POST with 405, each with a hint naming the method, content type and body keys.
**Over:** taking any body.
**Because:** setup is the one anonymous write. A JSON body forces a CORS preflight, so a page a LAN user visits cannot claim a fresh instance. Sign-in shares the check; with no cookie, it has nothing else to guard.

### Refusals name the next call
**Chose:** REST's and MCP's 401 hints name the exact call: before setup `POST /auth/setup` with its body; after, a Session from `POST /auth/sign-in`, which REST takes, or a Token from MCP login. A page called with any method but GET answers 405 with the same calls, not the page.
**Over:** pointing at the setup page in a browser; serving the page to every method.
**Because:** an agent with no browser and no docs needed about fifteen wrong turns to reach `tools/list` (#867); a POST that answered the page with 200 looked like success.
**Revisit if:** a page needs a form post.

### The Live stream is a streamed fetch
**Chose:** the UI reads `/api/v1/live` with `fetch` and parses the server-sent events itself; the SharedWorker gets the Session from the tab that joins.
**Over:** `EventSource`; the Session in the query string.
**Because:** `EventSource` cannot send a header, and a query string lands in logs.

### A request without a Caller fails closed
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a Caller.
**Over:** defaulting to any Caller.
**Because:** a missing Caller is a wiring bug, and guessing one opens everything.

### MCP takes any Host
**Chose:** rmcp's `Host` check off.
**Over:** loopback, `public_url`'s host and a list.
**Because:** the check stopped DNS rebinding from riding a browser's Session cookie into MCP. A rebound page has no bearer value to send.
**Revisit if:** a browser ever sends a credential on its own again.

### MCP login: Bowerbird is its own authorization server
**Chose:** the 2026-07-28 Authorization spec's required parts: protected resource metadata at `/.well-known/oauth-protected-resource/mcp`, a 401 naming it in `WWW-Authenticate`, authorization server metadata, the authorization code grant with S256 PKCE, `iss` on the redirect back, and `resource` checked when sent. The person signs in on the UI's `/authorize` page with a password or OIDC, then allows or denies the agent there. Only a Session can consent, and MCP takes only a Token.
**Over:** a Token made on a page; refresh tokens; scopes.
**Because:** the project's call (#521): agents log in like people, every `auth.token_lifetime` (`90d`). When a Token ends the client gets the 401 again and repeats the flow, so there is nothing to refresh. Every caller may call everything, so there is no scope to ask for.
**Revisit if:** an agent needs less than everything.

### A metrics Token only reads `/metrics`
**Chose:** `token_add`, from a person's Session only, makes a named Token whose JWT has `aud` `metrics` and no `exp`. `Auth::verify` answers no Caller for it, so REST, the Live stream and MCP refuse it; `authenticate_metrics`, on `/metrics` alone, takes it. Its row is a `token` ending 9999-12-31, which reads back as no end; Revoke sets the end to now, so retention forgets it. It needs no `server.public_url`, and a new password leaves it.
**Over:** a scraper on an agent's Token, which ends at `auth.token_lifetime` and may call every operation; a role on every Token; a new `credential` kind, which the stored table's CHECK refuses.
**Because:** the project's call: a named Token that can only read `/metrics`, is shown once, and never expires until it is removed. It signs nobody in, so a leaked one reads counts and Tracker ids.
**Revisit if:** something else needs a Token of its own.

### Agents named by Client ID Metadata Documents alone
**Chose:** `client_id` is the https address of the agent's metadata document, fetched (5 KiB at most) at each authorization; `client_name` names the Token, as one line of at most 64 characters without control, zero-width or text-direction ones, and `redirect_uri` must be in `redirect_uris`, exactly, except a loopback address may use any port (RFC 8252 7.3). Public clients only. The document is on the public internet: its host is resolved once and only a public address is connected to. While `server.public_url` is on loopback, so may the document be, over plain http too.
**Over:** Dynamic Client Registration; caching documents; a list of allowed hosts.
**Because:** 2026-07-28 deprecates registration, and Claude Code and the Claude apps both publish documents. With documents there is no client to store. Only a signed-in person's request makes Bowerbird fetch one, which bounds the fetches an outsider could cause; a login every 90 days does not need a cache. A link can still make that person's browser ask, so nothing on Bowerbird's own network is fetched. The cost: an agent whose document only a private network serves cannot log in.
**Revisit if:** a client we need only registers, or serves its document on a private network.

### Codes live in memory for a minute
**Chose:** a code is 256 random bits held in memory for 60 seconds, bound to the client, the exact `redirect_uri`, the PKCE challenge and the Session that allowed it; the first redemption, right or wrong, uses it up. A code whose Session ended, as at a password change, issues no Token. A bad authorization request is shown on the page rather than redirected with an error.
**Over:** codes in the store; OAuth's error redirect.
**Because:** a restart mid-login only makes the agent start again. Showing the error never sends the browser to an address that failed the check.
**Revisit if:** two instances serve one `public_url`.

### MCP login needs `public_url`
**Chose:** without `server.public_url` there is no metadata, MCP answers a bare 401, and no Token can be made or read.
**Over:** deriving addresses from the request's `Host`.
**Because:** the issuer and resource must be stable and absolute, and `Host` is the client's to choose.
**Revisit if:** operators often leave it unset.

