# Auth

Who gets into Bowerbird, how, and what each may do once in. Read it before you change sign-in, users, sessions, tokens, setup or MCP login. Most rules here close a way in that is not visible in the code around it, so a change made without them can open one again.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/auth-dark.svg">
  <img src="../diagrams/auth-light.svg" alt="A password or OIDC gives a session, MCP login gives an agent's token, and a person adds a token by hand. A proxy signs each request instead. Every request's signature is checked, and the row of a session or token. A failed check answers 401. A person alone manages users, tokens and sign-in, and may do everything else too; a token needs the scope of each call to REST, the live stream, MCP and /metrics.">
</picture>

A person signs in with a password or through OIDC and gets a **session**. A proxy in front of Bowerbird can sign them in instead: its signature is checked at every request, and there is no session. An agent goes through MCP login, which a signed-in person allows, and gets a **token**. A session and a token are JWTs with a row in one table, and every request checks both the signature and the row. A person may call every operation. A token may call those its scopes allow. Only a person changes who gets in, starts a search of many titles or applies a library search.

Bowerbird is made for a home network where the people trust each other. It is not hardened for the open internet.

## Who may do what

### A token has scopes, a person has all of them
**Chose:** five scopes: `read`, `request`, `manage`, `delete` and `metrics`. None brings another.
- `OPERATIONS` (`token_scope.rs` in `bowerbird-core`) is the one place that gives each operation its scope. A test fails for one without. `docs/agents.md` shows the same column, and a test compares the two.
- The registry's handler checks before the operation runs, so REST, MCP and every page share one check. A session goes through it too, and always carries all five. The routes with no operation behind them check for themselves: the operation list and the live stream need `read`, `/metrics` needs `metrics`.
- `Operation::also_needs` names a second scope for some inputs, such as `delete` for `title_update` with `seasons_deleted`. A plan is checked as the change is.
- A refusal is `forbidden`. It names every missing scope, also in `lacks`, and one of an operation is logged as `token.refused`. The pages open one dialog, Unauthorized, on an answer with `lacks`. Another service's `forbidden`, as for a wrong key, has none and shows where it was asked.
- `tools/list` leaves out each tool a token's scopes do not cover, and those that need a person. The server's instructions and the guide name what each scope is for, so an agent can still name the one it needs. A call to a tool left out is refused like any other.

**Over:** scopes for people; permissions per operation; levels, where `manage` brings `request`; listing every tool to every token, which is twice the bytes for one with only `read`.
**Because:** BEHAVIORS.md 9.3. An agent can be fooled by text from a site, such as a release name, and then does only what its token allows. People in one household trust each other, so the pages hide and disable nothing by scope.
**Given up:** `request` is enough to swap a held file for a worse release of the same title.
**Revisit if:** a person should only ask for titles.

### Managing users needs a person
**Chose:** `user_add`, `user_remove`, `token_add`, `token_set`, `token_remove` and a password change need a person, by a session or through the proxy, and refuse a token. Only a person can allow a new token.
**Over:** letting a token call them like any other operation.
**Because:** a token could give itself every scope, or add a user, sign in as that user and remove everyone else. The only way back would then be to wipe the store. A stolen token must also not outlast its removal.

### Only a person changes who signs in, or where
**Chose:** `password_sign_in::joint_check` refuses a token's save of:
- any `auth` key, or a secret under `auth.`
- `server.public_url`
- `server.custom_certificate`

**Over:** refusing the OIDC and password keys alone.
**Because:** `token_lifetime` decides how long an agent stays let in. The address and its certificate decide where people type their password and where the OIDC provider sends them. `server.metrics.enabled`, `server.mode` and `server.log_level` let nobody in, so agents may change them.

### Nothing over HTTP without a sign-in
**Chose:** REST and the live stream refuse a request without a valid session or token. MCP refuses one without a token. This holds before setup ("set up first") and after it ("sign in first"). There is no anonymous caller and no setting for one.
**Over:** anonymous access on loopback until the first user exists, or behind a single sign-on proxy.
**Because:** [invariant 3](../../INVARIANTS.md). One exception is enough to open everything. A proxy signs in a named person, by a signature.

### A request without a caller is refused
**Chose:** REST and MCP answer `unauthenticated` when no auth layer set a caller.
**Over:** falling back to some caller.
**Because:** a missing caller is a mistake in how the routes are wired, and guessing one would open everything.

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
**Chose:** the setup page offers an email and password. A sign-in provider is chosen later, on Settings > Sign-in and tokens. While passwords are on, `Auth` takes no identity from a proxy until setup is ended. `Auth::oidc_button` decides when the setup and sign-in pages show its button (BEHAVIORS 9.2).
**Over:** a provider's settings on the setup page.
**Because:** setup asks for as little as it can.

### Onboarding comes after setup and needs a sign-in
**Chose:** until setup is ended, a signed-in person is sent from every page to `/start` (BEHAVIORS 8.12). Each step calls the same operations as its Settings page, so an agent can do all of it too. The API and MCP stay open. No step connects an agent: that needs a public address or Tailscale, which a first run rarely has.
**Over:** asking for media paths on the setup page, before any sign-in; and leading only the home page to setup, with the rest of the menu open.
**Because:** a half set up Bowerbird shows empty pages and errors that setup is about to answer. Adding a media path writes config, which only a signed-in caller may do.

### A new install starts in shadow, and setup's Import step settles it
**Chose:** `config/settings.yaml` of a new install holds `server.mode: shadow` (`settings_config::new_install`). Skip on Import saves active; giving a first Radarr or Sonarr saves shadow again (`modeAfterImport`).
**Over:** a switch on the first step; shadow as the setting's default.
**Because:** nobody has to choose before they know what shadow is, and nothing downloads before setup ends with a Radarr or Sonarr beside it. Another default would turn an install without a saved mode to shadow.
**Cost:** Skip restarts Bowerbird.
**Revisit if:** the mode can change without a restart.

## Users

### A user is an email
**Chose:** the email is trimmed, lowercased and checked loosely: one `@`, no spaces. The UI asks for the display name at the first sign-in when there is none, and `user_set` changes it. Setup fills it from the email's part before the `@`.
**Over:** usernames, or OIDC's `sub` claim as the identity.
**Because:** BEHAVIORS.md 9.2. One key for every method lets the same person sign in either way.
**Revisit if:** a provider gives its users no stable, verified email.

### The log names a user by id
**Chose:** a log line has the user's id, and an error that may be logged leaves the email out. `AuthError::NotAllowed` shows it to the person signing in, and its log line does not.
**Over:** the email.
**Because:** a log gets shared when someone asks for help.

### The last user stays
**Chose:** `user_remove` refuses the last user.
**Over:** letting them go, so setup shows again.
**Because:** without a user, setup is open, and anyone on the network could take the install. To empty it on purpose, wipe the store.

## Passwords

### No lockouts, recovery, reset or email
**Chose:** a new password has at least 10 characters. There is no maximum and no rule about which characters. A shorter one stored earlier still signs in. A person changes only their own password, with `user_set`. No operation, host command or mail resets one. BEHAVIORS 9.15 says what is left after a lost password.
**Over:** lockouts, more password rules, reset mails.
**Because:** a minimum length stops one-word passwords like "root". Argon2id and the two limits below make guessing slow.
**Revisit if:** sign-in has to face the internet.

### A new password needs the current one
**Chose:** `user_set` takes a new `password` only with the right `current_password`, which counts as a sign-in try. A user with no password yet sets one without it. The page signs in again with the new password, because the change also ends its own session.
**Over:** a session alone.
**Because:** only the person who knows a password changes it. The limits on tries hold wherever a password is checked.
**Given up:** a person who signs in through the provider and forgot their password cannot set a new one.

### A new password ends every other way in
**Chose:** a password change ends all of the user's sessions and revokes all of their tokens, each logged as `token.removed`. The agents log in again. A token with `metrics` alone stays, because it changes nothing.
**Over:** keeping tokens until someone revokes them by hand.
**Because:** a person who changes a password after a leak expects the leaked one to open nothing. A token made with it is one more way in.

### At most two password hashes at once
**Chose:** a semaphore of 2 around every Argon2id hash and check. The rest wait in async code.
**Over:** one blocking task per request.
**Because:** anyone may try to sign in, and each check holds 19 MiB and a blocking thread. A burst would use up the memory and starve the store, which runs on the same blocking threads.

### Password sign-in has one limit for everyone
**Chose:** `auth.password.tries` (10 a minute) and `auth.password.hourly_tries` (100 an hour), counted for the whole install, in memory.
- Over either, the answer is 429 with the seconds to wait, before the store is read or anything is hashed.
- Right and wrong passwords both count.
- Each limit refills at an even pace: one every 6 s, and one every 36 s.
- OIDC, a proxy, setup and sessions are not limited.

**Over:** a limit per address or account, stored counts, growing delays, a lockout, counting only wrong tries, or a count that clears once an hour.
**Because:** counting every try needs no result, so a burst cannot slip past while its hashes run. The even refill lets a person in within 36 s once an attacker stops. A count per hour could keep them out for most of the hour.
**Given up:** the first minute can let through up to 20, and the first hour up to 200. While someone keeps trying, real users compete with them for each turn. A session or OIDC still gets in.
**Revisit if:** someone keeps the limit used up on an install without OIDC.

### Password sign-in can be turned off
**Chose:** `auth.password.enabled`, on by default and read live. BEHAVIORS 9.39 says who may turn it and the provider off.
- The JWT's `by_oidc` claim says that OIDC made the session. One without the claim counts as made by a password. `Caller::ProxyUser` says that the proxy signed the request.
- A start where the provider does not run lets a password sign in, whatever the switch says.
- With passwords off, a save by `Caller::ProxyUser` that changes the proxy's own settings, or leaves their email out of the lists, is refused. There is no session to undo it from, as OIDC has.

**Over:** a column that says how a session was made; a host command that turns the password back on.
**Because:** a leaked password is otherwise a way in for good. Only someone who came through the provider proves that it signs this person in. When the provider is gone, whoever runs the host turns the password on in `settings.yaml` and restarts.
**Revisit if:** the person who runs the host is not one of the install's users.

## The sign-in provider

### One provider beside the password
**Chose:** `auth.provider` names one of OIDC and the four proxies, or none.
**Over:** a switch for each; a proxy described by hand, with its header, keys address and issuer.
**Because:** two providers would need a rule for which one proves that passwords can go. A proxy described by hand is one wrong field away from trusting anyone's signature.
**Revisit if:** people use a proxy that is none of the four.

### The provider adds its users, by email and a list
**Chose:** the email must be in `auth.allowed_emails`, or its domain in `auth.allowed_domains`. Then the provider signs in the user with that email, and adds them when there is none, named by the `name` claim. OIDC's ID token must also hold `email_verified: true`, and an AWS header must not say it is false; the other proxies vouch for the email themselves.
- A save that leaves a provider on with both lists empty is refused. A start with such settings goes on, lets nobody in through it, and raises a `provider_allows_no_one` warning.
- A save that changes who signs in refuses a public mail domain (`PUBLIC_DOMAINS`) in `allowed_domains`. A stored one lets nobody in: `domains()` leaves it out, so a start goes on as with an empty list.
- `user_remove` keeps the email in `removed_user`. The provider refuses it until `user_add` adds the person again. Without that, a removed person would be back at their next sign-in.

**Over:** linking each `sub` to a user by hand; empty lists that let anyone in; refusing to start.
**Because:** a public provider such as Google vouches for anyone, so Bowerbird has to hold the gate. A public mail domain in the list would open it to everyone.
**Revisit if:** a private provider's users share no domain and are too many to list.

### A proxy's signature signs in each request
**Chose:** `Proxy::vouched` checks the header the proxy signs, at every request without a bearer. There is no session, so the proxy's own sign-in is the only one that ends.

| | Header | Algorithm | Made for this Bowerbird | Sign out |
|---|---|---|---|---|
| Google IAP | `x-goog-iap-jwt-assertion` | ES256 | `aud` | `/?gcp-iap-mode=CLEAR_LOGIN_COOKIE` |
| Cloudflare Access | `cf-access-jwt-assertion` | RS256 | `iss` is the team, `aud` its AUD tag | `/cdn-cgi/access/logout` |
| Pomerium | `x-pomerium-jwt-assertion` | ES256 | `iss` and `aud` are the host | `/.pomerium/sign_out` |
| AWS | `x-amzn-oidc-data` | ES256 | `signer` is the load balancer's ARN | its cookies are expired |

- The algorithm is fixed per proxy, never read from the header. `exp` and `nbf` get 30 s for clocks that differ.
- A bearer always wins, even an ended one, so an agent's token is never replaced by the person whose browser or tunnel carries it. `/mcp` never takes the proxy's identity.
- A user already here is looked up without the store's writer.

**Over:** a header with a plain email, trusted by the sender's address; a session made from the first signed request.
**Because:** anyone who reaches Bowerbird past the proxy can write a plain header. A session would outlive the proxy's sign-in, and a person removed there would stay in here for 30 days.
**Revisit if:** a proxy signs in people but not the live stream.

### A write another site sends through the proxy is refused
**Chose:** for a request without a bearer, `same_site` lets a write through only when `Sec-Fetch-Site` is `same-origin`. A browser leaves that out over plain HTTP. Then `Origin` must be Bowerbird's own address: the request's `Host`, `server.public_url` or `auth.pomerium.url`. A write with neither is refused.
**Over:** a token in each form; trusting the proxy's cookie to be `SameSite`.
**Because:** the proxy's cookie rides on every request a browser makes, another site's form too. A session does not need it: only our own page can send its bearer.
**Given up:** a script that gets past the proxy cannot write as a person. It uses a token.

### A proxy's keys are kept an hour
**Chose:** in memory. A request waits for a read only for a key id that is not known: at most once a minute, whatever the ids, and once in 5 s after a failure. Keys an hour old are read again beside the request, which goes on with the old one. While the address does not answer, the last keys stay in use. The address may be on the local network but never link-local (`AddressFilter::WEBHOOK`).
**Over:** a read at each request; keys pasted into a setting.
**Because:** anyone can send a made-up key id. A proxy on the same network is normal for Pomerium, and a link-local address is a cloud's metadata.

### Sign out also leaves the proxy
**Chose:** `/auth/sign-out` answers where the browser goes next, when the request came through the proxy. AWS has no such address, so the answer expires `AWSELBAuthSessionCookie-0` to `-3`.
**Over:** ending only Bowerbird's session.
**Because:** the next page would sign the person in again.
**Given up:** a load balancer with another cookie name stays signed in.

### OIDC and HTTPS need `server.public_url`
**Chose:** OIDC cannot be on without `server.public_url`. `joint_check` refuses such a save. A start with it goes on with OIDC off and a `setting_needed` warning ([settings.md](settings.md#a-setting-that-is-only-missing-never-stops-the-start)). HTTPS needs it the same way ([https.md](https.md)). Saving `auth.provider`, a provider's settings or `server.public_url` restarts Bowerbird.
**Over:** a check at start only; letting only the file set the two keys.
**Because:** the provider has to be told the redirect address. A check at start only would let a person save a setting that the next start leaves off.

### OIDC is written by hand, RS256 only
**Chose:** our own authorization code flow with PKCE (`oidc.rs`). The ID token must be signed with RS256 by a key from the provider's `jwks_uri`, read at each sign-in. Then the issuer, audience, `azp`, expiry and nonce are checked. The issuer must be https unless it is on loopback.
**Over:** the `openidconnect` crate; trusting TLS to the token endpoint in place of the signature, which OIDC Core 3.1.3.7 allows.
**Because:** RS256 is the one algorithm every provider must offer. `aws-lc-rs` is already linked for TLS, so the check adds no crate. A JOSE crate would bring a choice of algorithms and a second crypto library.
**Revisit if:** a provider signs only with ES256 or EdDSA, or needs `private_key_jwt`.

### OIDC finishes in the tab that started it
**Chose:** `/auth/oidc` answers the provider's address and an opaque pending value, which the page keeps in session storage. The provider sends the browser to `/sign-in`. That page posts the code, `state` and pending value to `/auth/oidc/callback` and gets the session.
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
**Because:** a person is waiting to sign in, so `http.request_timeout`, 30 seconds and up to 5 minutes, is too long.
**Revisit if:** OIDC needs the HTTP settings, such as a proxy.

## Sessions and tokens

### One table of credentials
**Chose:** every session and token is a JWT plus a row in `credential`: id, user, kind, a token's name, added, expires, revoked. It works while its row is there, not revoked and not expired. That is one lookup by id on every request.

| What happens | The user's session rows | Their token rows |
|---|---|---|
| Sign-out | this one is deleted | stay |
| New password | deleted | marked revoked, but for `metrics` alone |
| `token_remove` | stay | this one is marked revoked |
| User removed | deleted | deleted |
| Retention | deleted once expired | deleted once expired before the event log's cutoff |

A token's scopes are its rows in `token_scope`, read with that lookup, so `token_set` counts at the next call. A token without a row there is refused.

**Over:** scopes as a claim in the JWT, which a change could not reach; a column on `credential`; a list of signed-out sessions with a cutoff per user, beside a separate table of tokens.
**Because:** one mechanism ends both kinds, and the row that a list needs is also the row that ends it. A revoked token keeps its row so Activity and `event_list`'s `callers` can still name it.

### Sessions are JWTs in local storage
**Chose:** sign-in answers a JWT. The UI keeps it in local storage and sends it as `Authorization: Bearer`, as agents send their tokens. It lasts 30 days. Bowerbird signs nobody in by a cookie.
**Over:** a random value in an HttpOnly cookie, stored hashed.
**Because:** people and agents then sign requests the same way, and no browser sends one of Bowerbird's credentials on its own.
**Given up:** script running in the page can read the session.
**Revisit if:** the UI ever renders content it did not write, such as HTML from a metadata source.

### HS256 is written by hand on `hmac` and `sha2`
**Chose:** one 256-bit key and HMAC-SHA256, about 40 lines. The only header accepted is `{"alg":"HS256","typ":"JWT"}`, compared byte for byte before the payload is read. The signature is compared in constant time.
- The claims are `sub`, `jti`, `aud` and `exp`. A token that never ends has no `exp`, and a session made by OIDC also has `by_oidc`. Any other claim is refused.
- `aud` is `ui` for a session and `token` for a token. The row must match the user and the kind, so one never reads as the other.

**Over:** a JWT crate.
**Because:** only Bowerbird makes and checks these, so a shared key is enough. A crate brings a choice of algorithms, which is the classic JWT hole.
**Revisit if:** something other than Bowerbird has to check a session or a token.

### The signing key is a secret
**Chose:** the secret `auth.session_signing_key`: 32 random bytes as base64url, made at the first start. `settings_save` and `secret_remove` refuse it. A key of the wrong size stops the start.
**Over:** a file beside the database, a key in settings, or a new key at every start.
**Because:** a restart must keep everyone signed in, and as a secret the key is encrypted at rest ([secrets.md](secrets.md)). Deleting its file signs everyone out.

### A person makes a token by hand
**Chose:** `token_add` makes a named token with any scopes, shown once. It works as an agent's does, and needs no `server.public_url`. Left without a `lifetime` it lasts `auth.token_lifetime`; one with `metrics` alone never ends. `token_set` gives one that never ends no other scope. Such a token has a row ending on 9999-12-31, because the column takes no empty value.
**Over:** only `metrics` for a token made by hand.
**Because:** a script, and an agent with no browser, cannot go through MCP login. A scraper should not have to log in again, and a leaked `metrics` token shows only counts and names from config. Any more scopes on it would leak for good.
**Given up:** such a token sits in a file, and whoever reads the file has its scopes.

## MCP login

### Bowerbird is its own authorization server
**Chose:** the required parts of the MCP Authorization spec of 2026-07-28:
- protected resource metadata at `/.well-known/oauth-protected-resource/mcp`, named by a 401's `WWW-Authenticate`
- authorization server metadata
- the authorization code grant with S256 PKCE
- `iss` on the redirect back, and `resource` checked when it is sent

The person signs in on the UI's `/authorize` page, ticks the scopes, then allows or denies the agent. Both metadata documents and the 401 name `read` and `request`. The page starts with those two whatever the agent asks for, and `/auth/token` answers the scopes it got.
**Over:** a token made on a page and pasted, as the only way; refresh tokens; ticking what the agent asks for.
**Because:** agents then log in as people do. A token lasts `auth.token_lifetime` (`90d`). When it ends the agent gets the 401 and goes through the login again, so there is nothing to refresh. An agent that asks for everything would otherwise get it from a person who presses Allow without reading.

### MCP login needs `server.public_url`
**Chose:** without it there is no metadata, MCP answers a plain 401, and no agent can log in. A token already made still works.
**Over:** taking the address from the request's `Host`.
**Because:** the issuer and resource must be absolute and must not change, and the client picks `Host`.

### An agent is named by its metadata document
**Chose:** `client_id` is the https address of the agent's Client ID Metadata Document. Bowerbird fetches it at each login, 5 KiB at most.
- `client_name` names the token: one line, 64 characters at most, without control, zero-width or text-direction characters.
- `redirect_uri` must be in the document's `redirect_uris` exactly. A loopback address may use any port (RFC 8252 7.3).
- Only public clients are accepted: `none` must be in the document's `token_endpoint_auth_methods_supported`. Beside that list, `token_endpoint_auth_method` is only a preference, and ChatGPT's prefers a key. Without the list, the single field must be `none` or absent.
- The document's host is resolved once, and only a public address is connected to. While `server.public_url` is on loopback, the document may be there too, over plain http.

**Over:** Dynamic Client Registration, caching documents, a list of allowed hosts.
**Because:** the 2026-07-28 spec deprecates registration, and Claude Code, the Claude apps and ChatGPT publish documents. There is then no client to store. Only a signed-in person's request makes Bowerbird fetch one, but a link can make their browser ask, so nothing on Bowerbird's own network is fetched.
**Given up:** an agent whose document is only on a private network cannot log in.
**Revisit if:** an agent people need can only register, or serves its document on a private network.

### Codes live in memory for a minute
**Chose:** a code is 256 random bits, kept for 60 seconds. It is bound to the client, the exact `redirect_uri`, the PKCE challenge, the scopes and the session that allowed it, or the user the proxy signed in. The first try uses it up, right or wrong. If that session has ended or that user is gone, the code gives no token. A bad request is shown on the page, not sent back as a redirect with an error.
**Over:** codes in the store; OAuth's error redirect.
**Because:** a restart in the middle of a login only makes the agent start again. The browser is never sent to an address that failed the check.
**Revisit if:** two processes serve one `server.public_url`.

### MCP takes any `Host`
**Chose:** rmcp's `Host` check is off.
**Over:** a list of allowed hosts.
**Because:** the check guards against DNS rebinding, which rides on a browser's cookie. MCP takes only a token, never the proxy's cookie, and a rebound page has no token to send.
**Revisit if:** MCP takes a credential that a browser sends on its own.

## Routes and connections

### Sign-in is plain routes, and the UI draws the pages
**Chose:** the sign-in, setup, OIDC and MCP login routes (`ANONYMOUS_PATHS`) are outside the auth layer. The UI's files are served to anyone. The app asks `/auth/session` if it should show setup, sign-in or the display-name question.
**Over:** operations for these; pages drawn by the server.
**Because:** they must work without a caller, and OIDC needs browser redirects, which no operation can answer. The UI's files hold no data.

### Refusals name the next call
**Chose:** a 401 names the exact call to make next. Before setup that is `POST /auth/setup` with its body. After it, REST names `POST /auth/sign-in` and MCP names MCP login. A page called with any method but GET answers 405 with the same calls.
**Over:** pointing at a page in a browser; serving the page to every method.
**Because:** an agent without a browser took about fifteen wrong turns to reach `tools/list`. A POST that answered the page with 200 looked like success.

### The live stream is read with `fetch`
**Chose:** the UI reads `/api/v1/live` with `fetch` and parses the server-sent events itself. The SharedWorker gets the session from the tab that joins.
**Over:** `EventSource`; the session in the query string.
**Because:** `EventSource` cannot send a header, and query strings end up in logs.

### A request has 75 seconds to arrive
**Chose:** `serve` runs hyper itself (`http_server.rs`). A request's head has 75 seconds, idle time before it included, and its whole body has 75 more. Answers have no limit until Bowerbird stops; then those in flight get 30 seconds.
**Over:** `axum::serve`, which sets no timer; a limit on open connections; a limit for each part of a body.
**Because:** anyone may open a connection, and a request sent halfway would hold it until the client left. A limit per part would let a slow sender hold a connection, and a restart, for hours. The wait is over a minute so a client that calls once a minute keeps its connection.
**Revisit if:** many slow connections at once still use up the server.
