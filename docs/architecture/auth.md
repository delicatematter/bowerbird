# Auth

Who gets into Bowerbird, how, and what each may do once in. Read it before you change sign-in, users, Sessions, Tokens, setup or MCP login. Most rules here close a way in that is not visible in the code around it, so a change made without them can open one again.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/auth-dark.svg">
  <img src="../diagrams/auth-light.svg" alt="A password or OIDC gives a Session, MCP login gives an agent's Token, and a person adds a metrics Token. Every request's signature and row are checked. A failed check answers 401. A Session alone manages users and sign-in, a Session or Token calls REST and the Live stream, only a Token calls MCP, and all three read /metrics.">
</picture>

A person signs in with a password or through OIDC and gets a **Session**. An agent goes through MCP login, which a signed-in person allows, and gets a **Token**. Both are JWTs with a row in one table, and every request checks both the signature and the row. Everyone signed in may call every operation, except that only a person's Session changes who gets in.

Bowerbird is made for a home network where the people trust each other. It is not hardened for the open internet.

## Who may do what

### Every signed-in caller may call every operation
**Chose:** no roles and no scopes. A User or a Token may call anything, except what the next two entries keep for a Session.
**Over:** permissions per operation.
**Because:** BEHAVIORS.md 9.3. An install serves one household and its agents.
**Revisit if:** a less trusted person or agent needs access.

### Managing users needs a Session
**Chose:** `user_add`, `user_remove`, `token_add`, `token_remove` and a password change need a person's Session and refuse a Token. Only a Session can allow a new Token.
**Over:** letting a Token call them like any other operation.
**Because:** a Token could add a user, sign in as that user and remove everyone else. The only way back would then be to wipe the store. A stolen Token must also not outlast its removal.

### Only a person changes who signs in, or where
**Chose:** `password_sign_in::joint_check` refuses a Token's save of:
- any `auth` key, or a Secret under `auth.`
- `server.public_url`
- `server.lets_encrypt.enabled` and `server.lets_encrypt_email`

**Over:** refusing the OIDC and password keys alone.
**Because:** `token_lifetime` decides how long an agent stays let in. The address and its certificate decide where people type their password and where the OIDC provider sends them. `server.metrics.enabled`, `server.mode` and `server.log_level` let nobody in, so agents may change them. No save at all changes `server.listen`.

### Nothing over HTTP without a sign-in
**Chose:** REST and the Live stream refuse a request without a valid Session or Token. MCP refuses one without a Token. This holds before setup ("set up first") and after it ("sign in first"). There is no anonymous Caller and no setting for one.
**Over:** anonymous access on loopback until the first user exists, or behind a single sign-on proxy.
**Because:** [invariant 3](../../INVARIANTS.md). One exception is enough to open everything.
**Revisit if:** a proxy's identity should become the Caller.

### A request without a Caller is refused
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a Caller.
**Over:** falling back to some Caller.
**Because:** a missing Caller is a mistake in how the routes are wired, and guessing one would open everything.

## Setup

### Setup is the one anonymous write
**Chose:** while no user exists, every UI address shows the setup page. `POST /auth/setup` takes an email and password, creates the first user and signs them in. Apart from sign-in, it is the only write anyone may make. It refuses once any user exists, and works again after a wipe. `serve` warns when it starts without a user on an address other than loopback.
**Over:** a one-time code printed to the log, or refusing other addresses until a user exists.
**Because:** setup assumes that nobody else can reach the install yet, so it stays one simple step.
**Revisit if:** people run setup on a network they do not trust.

### Setup takes only a JSON body
**Chose:** `/auth/setup` and the other sign-in routes with a JSON body answer any other body with 415 and any method but POST with 405. Each answer names the method, the content type and the body's keys.
**Over:** taking any body.
**Because:** a JSON body forces a CORS preflight, so a web page that someone on the network visits cannot claim a fresh install.

### Setup sets up no sign-in method
**Chose:** the setup page offers an email and password. `Auth::oidc_button` decides the OIDC button for this page and the sign-in page: absent until setup is finished, as `onboarding_get` says, then disabled while both lists are empty. While `auth.password.enabled` is off it always shows, enabled: it is the only way in, and its refusal says what to fill in. OIDC itself is set later, on Settings > Sign-in and Tokens.
**Over:** a provider's settings on the setup page.
**Because:** setup asks for as little as it can.

### Onboarding comes after setup and needs a sign-in
**Chose:** until setup is ended, a signed-in person is sent from every page to `/start`, and the header has no menu. Its steps are Import (Radarr and Sonarr), Download client, Media paths, Scan, Trackers, and Complete. Each step uses the same fields as its Settings page and calls the same operations, so an agent can do all of it too. The last page opens once each step is done or was passed with Next or Skip, and its button calls `onboarding_skip`, which ends setup for good. With a `step`, the same operation only records that step as passed (`onboarding_step_passed`), so a restart or another browser keeps what was skipped. The API and MCP stay open. No step connects an agent: that needs a public address or Tailscale, which a first run rarely has.
**Over:** asking for media paths on the setup page, before any sign-in; and leading only the home page to setup, with the rest of the menu open.
**Because:** a half set up Bowerbird shows empty pages and errors that setup is about to answer. Adding a Media path writes Config, which only a signed-in caller may do. `ANONYMOUS_PATHS` did not grow.

### A new install starts in Shadow, and setup's Import step settles it
**Chose:** the first start in an empty state folder saves `server.mode: shadow` (`setup_mode::run`). Skip on Import saves Active; giving a first Radarr or Sonarr saves Shadow again (`modeAfterImport`).
**Over:** a switch on the first step; Shadow as the setting's default.
**Because:** nobody has to choose before they know what Shadow is, and nothing downloads before setup ends with a Radarr or Sonarr beside it. Another default would turn every older install without a saved mode to Shadow.
**Cost:** Skip restarts Bowerbird.
**Revisit if:** the mode can change without a restart.

## Users

### A user is an email
**Chose:** the email is trimmed, lowercased and checked loosely: one `@`, no spaces. The UI asks for the display name at the first sign-in when there is none, and `user_set` changes it. Setup fills it from the email's part before the `@`.
**Over:** usernames, or OIDC's `sub` claim as the identity.
**Because:** BEHAVIORS.md 9.2. One key for both methods lets the same person sign in either way.
**Revisit if:** a provider gives its users no stable, verified email.

### The last User stays
**Chose:** `user_remove` refuses the last User.
**Over:** letting them go, so setup shows again.
**Because:** without a User, setup is open, and anyone on the network could take the install. To empty it on purpose, wipe the store.

## Passwords

### No lockouts, recovery, reset or email
**Chose:** a new password has at least 10 characters. There is no maximum and no rule about which characters. A shorter one stored earlier still signs in. A person changes only their own password, with `user_set`. No operation, host command or mail resets one. After a lost password, OIDC still signs the person in, or another user removes them and adds them again. Without either, the store is wiped.
**Over:** lockouts, more password rules, reset mails.
**Because:** a minimum length stops one-word passwords like "root". Argon2id and the two limits below make guessing slow.
**Revisit if:** sign-in has to face the internet.

### A new password needs only a Session
**Chose:** `user_set` takes the new `password` without the current one. The page signs in again with the new password, because the change also ends its own Session.
**Over:** a second box for the current password.
**Because:** it works like every other password field. A Token still cannot do it.
**Revisit if:** browsers left signed in become a real risk.

### A new password ends every other way in
**Chose:** a password change ends all of the user's Sessions and revokes all of their agents' Tokens, each logged as `token_revoked`. The agents log in again. Metrics Tokens stay, because they sign nobody in.
**Over:** keeping Tokens until someone revokes them by hand.
**Because:** a person who changes a password after a leak expects the leaked one to open nothing. A Token made with it is one more way in.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and check. The rest wait in async code.
**Over:** one blocking task per request.
**Because:** anyone may try to sign in, and each check holds 19 MiB and a blocking thread. A burst would use up the memory and starve the store, which runs on the same blocking threads.

### Password sign-in has one limit for everyone
**Chose:** `auth.password.tries` (10 a minute) and `auth.password.hourly_tries` (100 an hour), counted for the whole install, in memory.
- Over either, the answer is 429 with the seconds to wait, before the store is read or anything is hashed.
- Right and wrong passwords both count.
- Each limit refills at an even pace: one every 6 s, and one every 36 s.
- OIDC, setup and Sessions are not limited.

**Over:** a limit per address or account, stored counts, growing delays, a lockout, counting only wrong tries, or a count that clears once an hour.
**Because:** counting every try needs no result, so a burst cannot slip past while its hashes run. The even refill lets a person in within 36 s once an attacker stops. A count per hour could keep them out for most of the hour.
**Given up:** the first minute can let through up to 20, and the first hour up to 200. While someone keeps trying, real users compete with them for each turn. A Session or OIDC still gets in.
**Revisit if:** someone keeps the limit used up on an install without OIDC.

### Password sign-in can be turned off
**Chose:** `auth.password.enabled`, on by default and read live. While it is off, no password signs in or can be set. Stored passwords, Sessions and Tokens stay.
- It can be off only while OIDC is on: a save is refused otherwise. A start where OIDC does not run lets a password sign in, whatever the switch says.
- A save turns it off only from a Session that OIDC made. The JWT's `by_oidc` claim says so; a Session without the claim counts as made by a password.
- A save turns OIDC off only from a Session that a password made.
- While both are on, a `password_sign_in` Warning suggests turning the password off.

**Over:** a column that says how a Session was made; a host command that turns the password back on.
**Because:** a leaked password is otherwise a way in for good. Only a Session made by OIDC proves that OIDC signs this person in. When the provider is gone, whoever runs the host turns the password on in the settings file or the environment and restarts.
**Revisit if:** the person who runs the host is not one of the install's users.

## OIDC

### OIDC adds its users, by verified email and a list
**Chose:** the ID token must hold `email` with `email_verified: true`. The email must be in `auth.oidc.allowed_emails`, or its domain in `auth.oidc.allowed_domains`. Then OIDC signs in the user with that email, and adds them when there is none, named by the `name` claim.
- A save that leaves OIDC on with both lists empty is refused. A start with such older settings goes on, lets nobody in through OIDC, and raises an `oidc_allows_no_one` Warning.
- `user_remove` keeps the email in `removed_user`. OIDC refuses it until `user_add` adds the person again. Without that, a removed person would be back at their next sign-in.

**Over:** linking each `sub` to a user by hand; empty lists that let anyone in; refusing to start.
**Because:** a public provider such as Google vouches for anyone, so Bowerbird has to hold the gate.
**Revisit if:** a private provider's users share no domain and are too many to list.

### OIDC and Let's Encrypt need `server.public_url`
**Chose:** OIDC cannot be on without `server.public_url`. `joint_check` refuses such a save. A start with it goes on with OIDC off and a `setting_needed` Warning ([settings.md](settings.md#a-setting-that-is-only-missing-never-stops-the-start)). Let's Encrypt needs it the same way ([lets-encrypt.md](lets-encrypt.md)). Saving `auth.oidc` or `server.public_url` restarts Bowerbird. The page shows OIDC's redirect address: `server.public_url` plus `/sign-in`.
**Over:** a check at start only; letting only the file set the two keys.
**Because:** the provider has to be told the redirect address. A check at start only would let a person save a setting that the next start leaves off.

### OIDC is written by hand, RS256 only
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). The ID token must be signed with RS256 by a key from the provider's `jwks_uri`, read at each sign-in. Then the issuer, audience, `azp`, expiry and nonce are checked. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate; trusting TLS to the token endpoint in place of the signature, which OIDC Core 3.1.3.7 allows.
**Because:** RS256 is the one algorithm every provider must offer. `aws-lc-rs` is already linked for TLS, so the check adds no crate. A JOSE crate would bring a choice of algorithms and a second crypto library.
**Revisit if:** a provider signs only with ES256 or EdDSA, or needs `private_key_jwt`.

### OIDC finishes in the tab that started it
**Chose:** `/auth/oidc` answers the provider's address and an opaque pending value, which the page keeps in session storage. The provider sends the browser to `/sign-in`. That page posts the code, `state` and pending value to `/auth/oidc/callback` and gets the Session.
**Over:** the JWT in the redirect's URL fragment; the pending value in a cookie.
**Because:** only the tab that started a sign-in holds its pending value, so nobody can sign a visitor in as themselves. The JWT never shows in a URL or the browser's history.
**Revisit if:** a provider cannot redirect to a page that runs script.

### The provider's discovery answer is kept an hour
**Chose:** in memory. Starts that come together share one request. A failed answer is kept 5 s. When reading the keys or the token fails, the answer is dropped and the next sign-in asks again; a refused code (400) does not drop it.
**Over:** a request at each start and each finish.
**Because:** anyone may start a sign-in, and a flood of them could get this install limited at the provider. The answer cannot go stale through settings: saving them restarts.
**Revisit if:** a provider moves its endpoints and does not keep the old ones for an hour.

### OIDC has its own HTTP client
**Chose:** a client from `bowerbird_http::client_builder` with a 15 s timeout. MCP login reads agents' documents with the same settings.
**Over:** the shared `HttpClient`.
**Because:** a person is waiting to sign in, so the HTTP settings' timeout is too long.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

## Sessions and Tokens

### One table of credentials
**Chose:** every Session and Token is a JWT plus a row in `credential`: id, user, kind, a Token's name, added, expires, revoked. It works while its row is there, not revoked and not expired. That is one lookup by id on every request.

| What happens | The user's Session rows | Their Token rows |
|---|---|---|
| Sign-out | this one is deleted | stay |
| New password | deleted | agents' are marked revoked |
| `token_remove` | stay | this one is marked revoked |
| User removed | deleted | deleted |
| Retention | deleted once expired | deleted once expired before the event log's cutoff |

**Over:** a list of signed-out Sessions with a cutoff per user, beside a separate table of Tokens.
**Because:** one mechanism ends both kinds, and the row that a list needs is also the row that ends it. A revoked Token keeps its row so Activity and `event_list`'s `callers` can still name it.

### Sessions are JWTs in local storage
**Chose:** sign-in answers a JWT. The UI keeps it in local storage and sends it as `Authorization: Bearer`, as agents send their Tokens. It lasts 30 days. No cookie is set anywhere.
**Over:** a random value in an HttpOnly cookie, stored hashed.
**Because:** people and agents then sign requests the same way, and no browser sends a credential on its own.
**Given up:** script running in the page can read the Session.
**Revisit if:** the UI ever renders content it did not write, such as HTML from a metadata source.

### HS256 is written by hand on `hmac` and `sha2`
**Chose:** one 256-bit key and HMAC-SHA256, about 40 lines. The only header accepted is `{"alg":"HS256","typ":"JWT"}`, compared byte for byte before the payload is read. The signature is compared in constant time.
- The claims are `sub`, `jti`, `aud` and `exp`. A metrics Token that never ends has no `exp`, and a Session made by OIDC also has `by_oidc`. Any other claim is refused.
- `aud` is `ui` for a Session, `mcp` for an agent's Token and `metrics` for a metrics Token. The row must match the user and the kind, so one never reads as the other.

**Over:** a JWT crate.
**Because:** only Bowerbird makes and checks these, so a shared key is enough. A crate brings a choice of algorithms, which is the classic JWT hole.
**Revisit if:** something other than Bowerbird has to check a Session or a Token.

### The signing key is a Secret
**Chose:** the Secret `auth.session_signing_key`: 32 random bytes as base64url, made at the first start. `settings_save` and `secret_remove` refuse it. A key of the wrong size stops the start.
**Over:** a file beside the database, a key in settings, or a new key at every start.
**Because:** a restart must keep everyone signed in, and as a Secret the key is encrypted at rest ([secrets.md](secrets.md)). Deleting its file signs everyone out.

### A metrics Token only reads `/metrics`
**Chose:** `token_add` makes a named Token for a scraper, shown once. It never ends until it is revoked, unless `token_add` gives it a `lifetime`. Its JWT has `aud` `metrics`, and `Auth::verify` answers no Caller for it, so REST, the Live stream and MCP refuse it. Only `authenticate_metrics` takes it. It needs no `server.public_url`. One that never ends has a row ending on 9999-12-31, because the column takes no empty value. A row in `metrics_token` marks it as a metrics Token. One made before that table has none, and is known by the 9999-12-31.
**Over:** an agent's Token, which ends and may call everything; a role on every Token; a third `credential` kind, which the stored table's CHECK refuses; a column on `credential`, which an older store lacks and open refuses.
**Because:** a scraper should not have to log in again, and a leaked metrics Token shows only counts and names from Config.

## MCP login

### Bowerbird is its own authorization server
**Chose:** the required parts of the MCP Authorization spec of 2026-07-28:
- protected resource metadata at `/.well-known/oauth-protected-resource/mcp`, named by a 401's `WWW-Authenticate`
- authorization server metadata
- the authorization code grant with S256 PKCE
- `iss` on the redirect back, and `resource` checked when it is sent

The person signs in on the UI's `/authorize` page, then allows or denies the agent.
**Over:** a Token made on a page and pasted; refresh tokens; scopes.
**Because:** agents then log in as people do. A Token lasts `auth.token_lifetime` (`90d`). When it ends the agent gets the 401 and goes through the login again, so there is nothing to refresh. There is no scope to ask for, because every caller may call everything.
**Revisit if:** an agent should get less than everything.

### MCP login needs `server.public_url`
**Chose:** without it there is no metadata, MCP answers a plain 401, and no agent's Token can be made or used.
**Over:** taking the address from the request's `Host`.
**Because:** the issuer and resource must be absolute and must not change, and the client picks `Host`.

### An agent is named by its metadata document
**Chose:** `client_id` is the https address of the agent's Client ID Metadata Document. Bowerbird fetches it at each login, 5 KiB at most.
- `client_name` names the Token: one line, 64 characters at most, without control, zero-width or text-direction characters.
- `redirect_uri` must be in the document's `redirect_uris` exactly. A loopback address may use any port (RFC 8252 7.3).
- Only public clients are accepted: `none` must be in the document's `token_endpoint_auth_methods_supported`. Beside that list, `token_endpoint_auth_method` is only a preference, and ChatGPT's prefers a key. Without the list, the single field must be `none` or absent.
- The document's host is resolved once, and only a public address is connected to. While `server.public_url` is on loopback, the document may be there too, over plain http.

**Over:** Dynamic Client Registration, caching documents, a list of allowed hosts.
**Because:** the 2026-07-28 spec deprecates registration, and Claude Code, the Claude apps and ChatGPT publish documents. There is then no client to store. Only a signed-in person's request makes Bowerbird fetch one, but a link can make their browser ask, so nothing on Bowerbird's own network is fetched.
**Given up:** an agent whose document is only on a private network cannot log in.
**Revisit if:** an agent people need can only register, or serves its document on a private network.

### Codes live in memory for a minute
**Chose:** a code is 256 random bits, kept for 60 seconds. It is bound to the client, the exact `redirect_uri`, the PKCE challenge and the Session that allowed it. The first try uses it up, right or wrong. If that Session has ended, the code gives no Token. A bad request is shown on the page, not sent back as a redirect with an error.
**Over:** codes in the store; OAuth's error redirect.
**Because:** a restart in the middle of a login only makes the agent start again. The browser is never sent to an address that failed the check.
**Revisit if:** two processes serve one `server.public_url`.

### MCP takes any `Host`
**Chose:** rmcp's `Host` check is off.
**Over:** a list of allowed hosts.
**Because:** the check guards against DNS rebinding, which rides on a browser's cookie. There is no cookie here, and a rebound page has no Token to send.
**Revisit if:** a browser ever sends a credential on its own.

## Routes and connections

### Sign-in is plain routes, and the UI draws the pages
**Chose:** the sign-in, setup, OIDC and MCP login routes (`ANONYMOUS_PATHS`) are outside the auth layer. The UI's files are served to anyone. The app asks `/auth/session` if it should show setup, sign-in or the display-name question.
**Over:** operations for these; pages drawn by the server.
**Because:** they must work without a Caller, and OIDC needs browser redirects, which no operation can answer. The UI's files hold no data.

### Refusals name the next call
**Chose:** a 401 names the exact call to make next. Before setup that is `POST /auth/setup` with its body. After it, REST names `POST /auth/sign-in` and MCP names MCP login. A page called with any method but GET answers 405 with the same calls.
**Over:** pointing at a page in a browser; serving the page to every method.
**Because:** an agent without a browser took about fifteen wrong turns to reach `tools/list`. A POST that answered the page with 200 looked like success.

### The Live stream is read with `fetch`
**Chose:** the UI reads `/api/v1/live` with `fetch` and parses the server-sent events itself. The SharedWorker gets the Session from the tab that joins.
**Over:** `EventSource`; the Session in the query string.
**Because:** `EventSource` cannot send a header, and query strings end up in logs.

### A request has 75 seconds to arrive
**Chose:** `serve` runs hyper itself (`http_server.rs`). A request's head has 75 seconds, idle time before it included, and its whole body has 75 more. Answers have no limit until Bowerbird stops; then those in flight get 30 seconds.
**Over:** `axum::serve`, which sets no timer; a limit on open connections; a limit for each part of a body.
**Because:** anyone may open a connection, and a request sent halfway would hold it until the client left. A limit per part would let a slow sender hold a connection, and a restart, for hours. The wait is over a minute so a client that calls once a minute keeps its connection.
**Revisit if:** many slow connections at once still use up the server.
