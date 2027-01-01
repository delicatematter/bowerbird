# Trackers at run time

This doc records what happens when Bowerbird calls a tracker's site: what it sends, how it signs in, how often it may call, and what it does when the site says no. Read it before you change a site request, the sign-in, a rate limit, a feed poll or a link fetch. A mistake here can lock or ban a person's account, or send their key to the wrong place. A test run never shows either.

What an adapter must convert, and how one is checked, is in [indexers.md](indexers.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tracker-calls-dark.svg">
  <img src="../diagrams/tracker-calls-light.svg" alt="Before a call to a site, Bowerbird checks that the tracker is on, that no sign-in hold stops it, that its daily quota has calls left and that its rate limit gives it a turn. If not, no call goes out. The site's answer then decides. A good page clears every failure of polls and searches. No answer is tried again and raises a warning after an hour. A 429 or 503 pauses the tracker and raises a warning after a day. A refused key or sign-in, or a page the adapter cannot read, makes the tracker failing with a warning at once.">
</picture>

Two ideas run through all of it. First, every call goes through one gate, whoever asks: a feed poll, a search, a sign-in step or a link fetch. Second, a failure is sorted by who can fix it. A site that is down or busy fixes itself, so Bowerbird waits before it warns anyone. A refused key or a changed page needs a person, so it warns at once.

## Site requests

### A request goes to the hosts only, with keys filled on the wire
**Chose:** Bowerbird sends every site request itself, under these rules:

- **Hosts.** The URL's host must be in the header's `hosts` or be the host of the tracker's `url`. Hosts match by exact name, so an adapter also lists a download subdomain whose links hold a key. A link with no key [may go elsewhere](#a-link-with-no-key-may-leave-the-hosts). A secret may not be part of the host.
- **https.** A host is reached over https on its usual port. Plain http, or another port, works only as the tracker's `url` has it. So a link never sends a key in clear for a site on https.
- **A secret keeps to its address.** On the host of the tracker's `url`, a request, session or link that carries a secret goes only to that `url`'s scheme and port. One with none may also use https on its usual port. A site that moved from http to https therefore needs its `url` changed and its secrets given again, as [any moved address does](secrets.md#a-moved-address-needs-its-secret-again).
- **Redirects.** None is followed; the 3xx reaches `parse`. Only a release link is followed, by hand ([below](#the-indexer-fetches-its-own-link)).
- **Markers.** They are filled as the request leaves. Every access value but the user name ([below](#a-user-name-stays-in-what-a-script-reads)) in the answer's status line, headers and body is marked again before `parse` sees it, whether plain, percent-encoded or escaped as JSON or HTML, by name or by number.
- **Size.** A body over the script host's 4 MB string limit fails the request.
- **Links.** They are capped, and one with a control character is dropped, because qBittorrent reads each line of `urls` as a download.
- **Names.** They are capped. A control character becomes a space and an invisible one is taken out, so a name reads the same to a person and an agent.
- **What an agent reads.** Text of a site reaches people and agents in many fields: names, categories, errors, page bodies. So hidden characters are taken out in one place, `shown_text::clean`, on every operation's answer and every live event. Paths, tags and settings stay exact, since they are sent back.
- **Magnets.** A magnet with two different v1 hashes is refused at the fetch (`client_download_id::names_two`): the download client picks one, and nothing says which. Nothing fetches a magnet, but its markers are filled before the download client announces to whatever it names. So a magnet listing is dropped as `bad_link` unless every marker in it sits in a `tr=` tracker on the hosts. The user name alone may also sit in `xt`, `dn` or `xl`: it can be a word of the release's name, and those never hold a key.

**Over:** the shared client's own redirect following; giving the adapter the values.
**Because:** a redirect could take the filled request to any host. Marking the answer means that a passkey the site puts in its links is stored as a marker. The address one of the hosts resolves to is not checked: a tracker may sit at home, or behind a proxy that resolves for it. Over https, a name pointed at an inside machine fails the certificate check. A tracker on plain http has no such check.
**Revisit if:** a site echoes a secret in a form that marking does not find (next entry).

### A key is found plain or percent-encoded, never transformed
**Chose:** marking looks for each access value as it is, and percent-encoded once or twice (`⟦access:passkey:pct⟧`).
**Over:** also its base64, base64url, hex, SHA-1 and SHA-256 forms.
**Because:** no recorded site echoes a transformed key, and each transform is one more form of marker that a stored link could carry.
**Revisit if:** a site echoes a key transformed. The key scan on fixtures is what would show it.

### A user name stays in what a script reads
**Chose:** the value of the secret variable `username` is not marked in the answer that `parse` and `login` get, nor in a release's name. It is marked in Recent site responses, fixtures, links, errors and logs.
**Over:** marking it everywhere; a field by which an adapter says so; filling markers back into a name after `parse`.
**Because:** a user name such as `film` is also a word of release names, tags and class names. Marked there, a release matches nothing and a page may not parse. A site shows a user name to its other members, so an adapter gains little by it. Filling markers back would let an adapter show a key by putting its marker in a name.
**Revisit if:** a password or key turns out to be a common word too.

### A tracker's proxy is its own
**Chose:** a tracker's `proxy` builds that tracker's own HTTP client, which shares every rate limit with the rest. Sign-in, feed, search, link fetch and `indexer_test` all use it. An https request goes through a CONNECT tunnel, so TLS is checked end to end. The address is `http://host:port` alone. No client reads `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY`: metadata, the download client, Sonarr and Radarr always go direct.
**Over:** one proxy setting for everything; reqwest's default of reading the environment; SOCKS or an https proxy; a user and password in the address.
**Because:** one site may be reachable only through a proxy, while every other host must stay direct. The environment can only send every host through one proxy. A proxy with no credential is no secret, so it is a plain field. A proxy that is down, or will not open the tunnel, fails at connect. The site never saw that call, so it costs no quota and no sign-in, and the error names the proxy.
**Revisit if:** a tracker on plain http needs a proxy. reqwest sends it a plain proxy request, so a proxy's refusal there reads as the site's own 403.

### An off tracker is left out of the indexers
**Chose:** `enabled: false` keeps a tracker in config and in `tracker_list`, but leaves it out of the indexers the engine asks. The engine then treats it as removed. It is not searched, polled or signed in to, its `indexer_failing` closes, and a chosen release of it is refused at the grab. `indexer_test` still calls it when a person asks.
**Over:** an `enabled` check in each engine path; a grab that waits for the tracker to come back.
**Because:** one filter where the indexers are built covers every path that calls a site, now and later. A tracker may stay off for good, and a job waiting on it would hold back a title that other trackers have. A live test is how a person checks a site before switching it on.
**Revisit if:** switching a tracker off and on often refuses releases that someone wanted.

### A tracker's state is read from what Bowerbird holds
**Chose:** `tracker_list` works out the state ([vocabulary.md](vocabulary.md), Standing) with no call to the site, and Settings adds what the feed knows. A session made with an older access counts as none. So does one that a sign-in has locked.
**Over:** a test call per tracker; one state worked out in `bowerbird-indexers`; waiting for the session's lock.
**Because:** a call made to show a page spends quota and can lock an account. The feed lives in the engine, which the indexers crate cannot name. A sign-in holds the lock across requests and rate limit waits, so waiting for it could stall the page for minutes.
**Revisit if:** a state needs a fact that only a call to the site gives.

## Signing in

### Bowerbird signs in with the form `login` describes
**Chose:** a header with `sign_in: [form]` wants a user name and password. With none listed, the secret `variables` are the whole sign-in: Bowerbird fills their markers, and a person fixes a wrong key on the tracker's page.

For a form, `login` returns [one request at a time](../adapters.md#a-site-with-a-sign-in-form). Bowerbird sends each request, to the hosts only and under the rate limit, and holds every cookie.

- **When.** Bowerbird signs in when it has no site session. When `parse` throws `signed_out`, it signs in again once and sends the request again. A link fetch does not sign in again, so a grab after the site ended the session fails until the next poll.
- **Proof.** `session_cookie` names the cookie that proves the sign-in. `()` signs in only if the site set it. Without a `session_cookie`, any cookie will do.
- **Cookies.** The adapter sees each as a marker, `⟦access:session.<cookie>⟧`, filled only on its own site requests. So a site that sets its form token as a cookie too can get it back.
- **Limit.** `SIGN_INS_PER_DAY`, counted by UTC day ([how](#the-first-sign-in-after-a-start-is-not-counted)).

How a sign-in ends decides what it costs:

| What happened | Counted | Then |
|---|---|---|
| Signed in | yes, but for the first after a start | |
| Refused: `signed_out`, a 401 or 403 page, no `session_cookie` | yes | failing, and held |
| Any other end after a value of the access left, such as a `challenge` | yes | failing, and held |
| It ended before any value of the access left | no | no hold |
| No HTTP answer: connection, TLS, proxy or timeout | no | reads Not answering; tried at the next poll or search, at most `UNANSWERED_SIGN_INS_PER_HOUR` (4) an hour |
| Cut off by a stop or restart | no | nothing recorded |

**Over:** a cookie jar per HTTP client; letting `login` read the cookies; trying a refused sign-in again at the next poll.
**Because:**

- A jar in reqwest would follow the client, not the tracker, and send one site's session to another site on the same host.
- An adapter that saw a cookie could leak it into a listing.
- Sites lock an account after a few failed sign-ins. So a wrong password is tried once, and a sign-in the site may have counted is held like a refusal.
- A second factor or a CAPTCHA asks for a person, so Bowerbird never tries one.
- The day's limit stops a site that ends every session from turning each poll into a sign-in.

A site that asks for a CAPTCHA at every sign-in gets no form: a person [pastes a cookie](../../ADD_TRACKER.md#a-site-where-only-a-person-can-sign-in) from their browser. They renew it by hand when it expires, so it is only for a site with no other way in.

`sign_in` stays a list because stored adapters hold one ([rust.md](../conventions/rust.md#stored-records)).
**Revisit if:** a site sets its session through script on the page, or needs a field that `login` cannot see, such as a token worked out in JavaScript.

### A sign-in hold is stored, and only a person ends it
**Chose:** a held form sign-in is stored in `indexer_sign_in_hold`: since when, why, and the error that calls fail with. Why is `refused`, or `unexpected` for an answer that is no sign-in. A hold ends in one of two ways:

- `sign_in_hold_clear`, which is Retry sign-in on the tracker's page. It is logged with its caller and signs in nothing itself. The next poll or search signs in once.
- A change of the tracker's access, even one made while Bowerbird was stopped. The record keeps an Argon2 hash of the access it was made with. A hash that cannot be read counts as another access.

A tracker that is removed and added back with the same id and access is still held.
**Over:** a hold that expires; one in memory alone; a field on the `indexer_rate_limit` record; a plain SHA-256 of the access.
**Because:** a hold that expires, or that a restart lifts, posts a wrong password again and again, which is how sites lock accounts. No answer is no refusal: holding it would stop a tracker for good because its proxy was down for a moment. The rate limit record is written by `bowerbird_http`, which knows nothing of holds, and a tracker can be held before that row exists. A fast hash of a password is cheap to guess from a copy of the database. Argon2 costs tens of milliseconds, paid when a hold is made and once per held tracker after a start.
**Revisit if:** an access must be compared on every call, where that cost would show.

### A site session lives in memory alone
**Chose:** the cookies of a form sign-in live in `SiteSessions`, per tracker, and nowhere else. After a start, the first call that needs the tracker signs in under the session's lock. Calls that wait on the lock share that one sign-in.
**Over:** the cookies sealed in the store across a restart.
**Because:** every start signs in from scratch, so no session outlives the process. The day's limit still bounds what restarts cost a site.
**Revisit if:** a site locks accounts that sign in once per start.

### The day's sign-ins are stored before the sign-in
**Chose:** the count is stored before its sign-in is sent. One that cannot be stored fails the call. It sits as plain text in the `indexer_site_session` row, beside an empty cookie jar sealed with the access.
**Over:** a table of its own; the count inside the seal; logging the failure and signing in anyway.
**Because:** the limit is a promise to the site, so a sign-in that Bowerbird could forget at a restart is one it must not make. The seal opens only with the same access, so a count made with another password goes with it.
**Revisit if:** a site counts sign-ins per account across password changes.

### The first sign-in after a start is not counted
**Chose:** the first sign-in after a start uses none of the day's three. Every later one in the run does. Once the three are spent, a start signs in nothing until 00:00 UTC.
**Over:** counting every sign-in; counting only those for sessions the site ended, which means keeping the cause of each.
**Because:** the limit guards against a site that ends every session. If every sign-in counted, a few restarts would lock a tracker out with sessions the site never ended. With one free per start, such a site sees three a day plus one per start until the three are spent, then none.
**Revisit if:** a site locks an account for the sign-ins that a burst of restarts makes.

## When a tracker fails

### One rule for when a tracker is failing
**Chose:** the four causes below. A failing tracker has one `indexer_failing` warning with the latest failure's message, and `bowerbird_indexer_failing` is 1. A new cause also brings back a dismissed warning; new words alone do not. The warning closes when the failure clears, or when the tracker leaves config.

It also closes when a save changes what the tracker calls its site with: its address, proxy, adapter, variables or keys (`CalledWith`). The feed's record forgets its failing cause, last error, `unanswered_since`, `refused_since` and `worked_at` then, because they came from other values. `trackers_followed` compares the values after each save, Prowlarr's too, so a new seeding rule clears nothing.

| Cause | When | Raised by | Jobs wait for links | Cleared by |
|---|---|---|---|---|
| `refused` | the adapter's `signed_out` or `challenge`; a challenge page; a 401 or 403 page, also in a sign-in step; the day's sign-ins spent | a feed poll or search | yes | a good poll or search, or a grab |
| `changed` | the adapter's `changed`; its own error (a Rhai error, a limit hit, a page of the wrong shape, a request off its hosts, a feed not newest first); any other 4xx page but 408 and 429 | a feed poll or search | no | a good poll or search |
| `mostly_dropped` | more than half of a page's listings dropped (`MOSTLY_DROPPED`) | a feed poll or search | no | a good poll or search |
| `link_refused` | a 401 or 403 on a release link that is no challenge page | a grab | yes | a grab |

**Over:** the feed's `error` alone; a warning per failed poll.
**Because:** each cause needs a person, and comes back on every call until it is fixed. With no grab due, nobody would hear of it otherwise. A site that is only down (a 5xx, a timeout, a 408) fixes itself, even when the adapter cannot read its error page. A poll asks for no link, so it cannot clear `link_refused`. `changed` and `mostly_dropped` ride on `OperationError::indexer_failing`, not on new `ErrorKind`s. To every other surface they are `unavailable`, and only the engine acts on the cause.
**Revisit if:** an adapter's feed fails while its search works, which flips the warning on each; or a site signs out its feed while its links still work.

### A link refused with 401 or 403 is the tracker failing
**Chose:** `forbidden` from the link fetch is `link_refused`. The job waits, the feed's `failing` shows why, and jobs from that tracker try again ten minutes later.
**Over:** refusing the release, as every other 4xx does; storing it in the feed's own `error`.
**Because:** a wrong or expired key would refuse every release from that tracker in turn, and fixing the key would not bring them back. A feed can still work while links are refused, so this must not count as a failed feed.
**Revisit if:** a site answers 403 for one release that it holds back, not for a bad key.

### A 4xx page is an answer
**Chose:** when `parse` throws nothing typed, or only `site_said`, the page's 4xx decides, as in the table. A 401 or 403 reads as `signed_out`: a form session signs in again once, and a key tracker reads Unauthorized. The adapter's own `signed_out`, `call_limit`, `challenge` and `changed` still win. `call_limit` is for a site that answers its call limit with a 403: the tracker waits as after a 429. A sign-in step on a page that is not 2xx reads the same way, and there a 401 or 403 is held.
**Over:** trusting `site_said` on any status; asking each adapter to sort 4xx itself.
**Because:** the shipped adapters throw `site_said` on any status but 200. So a 404 after a site moved read as an outage, which nobody but a person can fix. 408 and 429 are the site asking for patience.
**Revisit if:** a site answers a 4xx for an outage, such as 404 during maintenance.

### A release is refused for its link on its tracker alone
**Chose:** a link that fails `unavailable` is asked for again after 10, 20, 40 and 80 minutes. The tries are kept on the job (`link_tries`), and the fifth refuses the release. A try with a rate limit wait or a failing cause does not count, nor one while the feed's record has `failing`, `unanswered_since` or `refused_since` (`has_failure`).

A refusal for a link carries `link`, with the tracker. That covers the fifth try, a 4xx, a file that is no torrent and `wrong_torrent`. Decide then matches the name and the tracker. When the tracker next hands over a link for a download (`Worked::Link`), its link refusals are marked `ended`. Every reader leaves an ended one out, and the row stays: a new refusal of the same name, tracker and part finds it and is `lasting`, which nothing ends but `title_clear_refusals`.
**Over:** asking without end; refusing by name alone, as for what a download holds; a refusal that ends after a set time; a setting for the tries.
**Because:** one dead link held a film for good, while another release of it was there. Any tracker can list any name, so one tracker's bad link says nothing of the same name elsewhere. A tracker's settings go wrong and keys expire, so a refusal must not outlive that. A link that works is the proof that it is over, where a clock would only guess.
**Costs:** a film waits for a tracker that is down, even for days, while another tracker has a good release.
**Revisit if:** trackers that are down for days hold films up often.

### A challenge page is no refused key
**Chose:** a page with the header `cf-mitigated: challenge` is a challenge page, whatever its status (`bowerbird_http::is_challenge`). It comes before the status rule above.

- A feed or search page reads as `challenge`, unless the adapter threw something typed. A form session is not signed in again, and a key tracker does not read Unauthorized.
- A sign-in step stops there. It is held only once the access went out.
- A release link, a metadata source or Sonarr that answers one is down (`HttpError::Challenge`).

**Over:** reading the page's body for signs of one; leaving it to each adapter.
**Because:** Cloudflare sends a challenge as a 403, which read as a refused key. Signing in again then cost one of the day's sign-ins and ended in a hold. Cloudflare names a challenge in this header ([Detect a Challenge Page response](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/)), so one check covers every adapter. A challenged feed or search comes back every poll, so it raises the `refused` warning. A link is tried again as down, because the same site's pages already raise that warning.
**Revisit if:** a site's check in front sends no such header.

### An hour with no answer is one warning
**Chose:** a feed poll or search that fails `unavailable`, with no failing cause and no rate limit wait, went unanswered. The first one stores `unanswered_since`, for a tracker with a feed or without, and the row reads Not answering at once. A failure an hour or more later (`UNANSWERED_FOR`) raises one `tracker_unavailable`. Any answer clears both: a page, a link, or a failure with a cause.
**Over:** a warning at the first failure; a setting for the hour; reading only the feed's last poll.
**Because:** a site down for minutes fixes itself. A night of reset connections does not, and nobody would hear of it. An hour spans several feed polls. Only searches call a tracker with no feed, so they must count the same. The check runs at a failure, so a rarely searched tracker warns at its next failed search.
**Revisit if:** a tracker is searched so rarely that the warning comes too late to matter.

### A day of being asked to wait is the same warning
**Chose:** when a site asks to wait (a 429, a 503, or the pause after one), the first time stores `refused_since`. One a day or more later (`REFUSED_FOR`) raises the same `tracker_unavailable`, and sets `unanswered_since` to that first time. Any answer clears both. A spent daily quota stores nothing. A feed poll that meets a pause waits: `feed_list` shows `waits_until` and no `error`.
**Over:** a second kind of warning; the hour of an unanswered tracker; a timer that looks at waiting tasks.
**Because:** a waiting search is no failure, so a tracker with no feed that answered 503 for days told nobody. Sites slow callers down for hours and then recover, so an hour is too soon. A waiting search asks again at most 6 hours after each refusal, so checking then is soon enough. The quota resets by itself.
**Revisit if:** a site is known to slow callers for longer than a day.

## Rate limits and quotas

### Rate limits live in the HTTP client, and a tracker's is stored ahead
**Chose:** the shared `HttpClient` holds a token bucket per service. For a tracker, the next due time, the pause and the daily count are also stored in `indexer_rate_limit`:

- The row is written up to 5 calls ahead, at most the tracker's `at_once`. It is written before a call goes, and only once a call passes what is stored.
- A save keeps the later value of each field.
- A clean stop stores the exact state in place of the one written ahead, and no turn is given after it.
- A restart reads the row at the tracker's next call or `tracker_list`.
- A save that fails is logged, and calls go on under the limit in memory.
- A row that cannot be read refuses the tracker's calls.

Metadata sources and import sources stay in memory. A pause (`PauseBounds`) follows the site's Retry-After, from 10 minutes to 6 hours for a tracker and up to an hour for any other service.
**Over:** memory alone; a write on every call; a write only at shutdown or on a timer.
**Because:** a site counts what it was sent, not what Bowerbird remembers. Without the row, a restart would send a new burst and start the day's count again. Writing ahead costs one small write per 5 calls. A crash can then cost up to 5 calls, but never grant one. A write only at shutdown or on a timer loses everything in a crash. Going on without a readable row would grant what the row exists to prevent. A save rebuilds the indexers, and `indexer_test` builds its own, so only the shared client sees every call. The cap stops a far-off Retry-After from silencing a tracker for days, and one call in 6 hours is still polite.
**Revisit if:** several Bowerbird processes share one account, since each reads the row once; or crashes are so frequent that 5 calls each matter to a small `daily`.

### A daily quota resets at 00:00 UTC and refuses at once
**Chose:** `rate_limit.daily` (`100/d`) counts a tracker's calls of every kind from 00:00 UTC: feed, search, sign-in and each hop of a link. Once it is spent, a call fails at once and says when it resets. A feed that meets it waits: `quota_resets_at` in `feed_list` and on the `new_releases` run, and no `error`.
**Over:** a rolling 24 hours; queueing the call until the reset.
**Because:** a fixed reset needs one count and one day number. A rolling day would need a time for every call. A wait of hours would hold up a poll or a round that has other work, and both already try again on their own.
**Revisit if:** a site counts a rolling day and Bowerbird runs close to its quota. Until then, set `daily` one `at_once` below the site's number.

### Searches leave a feed its share of the quota
**Chose:** a search's calls, its sign-in too, go through `HttpClient::search_turn`. It refuses once the calls left are only the feed's share. The share is the polls still to come before 00:00 UTC, times the pages the last poll read. It is counted as the turn is given, so searches at the same moment cannot eat into it. Feed polls and link fetches may use any call left. The share is 0 while `new_releases` or `check_new_releases` is off, and when a whole day's polls would need the whole quota.
**Over:** counting the most pages a poll may read; a setting for the share; two quotas.
**Because:** a missed poll loses new releases, while a search can wait. The last poll's pages are the best guess for the next. The most a poll may read is 20 pages, or 1,920 calls a day at one poll per 15 minutes, so a quota of 600 would never search. And a quota too small for a day's polls would otherwise stop every search, every day.
**Revisit if:** polls often read more pages than the one before, so a day's last polls still wait.

### A search held back by limits waits as a task
**Chose:** `search_wait` says why a tracker takes no search now, and until when: a pause, a turn past the longest wait, or a spent quota. A job that no tracker took ends canceled, and one that some took ends as usual. What is left, the parts and the trackers still to ask, goes on the title's `title.search` task, in the transaction that ends the job. The task stays queued with `waits`. The queue skips it and reads the waits again when the first one ends, at most a minute apart. A site's 503 with no Retry-After pauses a tracker as a 429 does. Pauses in a row double, from 10 minutes to 6 hours. A tracker that gave a search no answer is still to ask too, though its job ends failed or with what the others brought. It waits 10 minutes from its last unanswered call (`FeedRecord::unanswered_at`), and any answer ends the wait.
**Over:** the job running until the tracker answers; a new job state; failing, and leaving it to the schedules.
**Because:** a running job holds its parts, so a feed's release could not start one, and what the other trackers found would wait. The queue already survives a restart, shows on every page and can be canceled. No schedule would search for it again.
**Revisit if:** a search waits for days on one tracker while the others could be asked again.

### One search at a time waits at a tracker
**Chose:** each tracker has a line of waiting searches. One holds the turn, and the turn goes round the titles that wait.
**Over:** letting every search queue in the rate limit.
**Because:** the rate limit then never queues more than one search, so no search waits past its limit of 5 minutes. One title's many searches cannot hold back another title's one.

### A call that never reaches the site spends no quota
**Chose:** a request that fails to connect (DNS, refused, connect timeout, TLS) gives its charge back to the day's quota. So does a call dropped by a pause while it waits its turn. Its turn stays spent. Any answer counts, even a 5xx.
**Over:** counting every turn.
**Because:** otherwise a site out of reach uses up its quota on calls it never saw, and stays refused for the rest of the day once it is back. With the turn still spent, it is not asked faster.
**Revisit if:** a site counts a connection that failed in TLS.

### After a crash, calls charged ahead read as `reserved`
**Chose:** the row also keeps `quota_made`, the calls really made by that write. After a crash, `used` is that count and `reserved` is the rest of the charge. Both count against `left`. Only `tracker_list` tells them apart. A clean restart reserves none, but keeps what a crash that day reserved.
**Over:** showing the whole charge as `used`; a write on every call.
**Because:** the charge must stay, since a restart never grants a call. But a reader must not be told of calls that never happened. A call made after the last write is not in the row and reads as reserved, so `used` plus `reserved` never misses one.
**Revisit if:** someone needs the exact count across a crash in mid-burst.

## Feeds

### Every adapter has a feed, and the tracker turns it off
**Chose:** every adapter must have `feed_request`. A tracker's `check_new_releases: false` turns its feed off, and then only an ask or a part's first search reaches it ([searching.md](searching.md)). The `new_releases` schedule and the rate limit set the pace.
**Over:** a header `feed` that excuses an adapter from `feed_request`; an interval per tracker.
**Because:** every site read so far lists its newest first. Two switches for one feed, and a second pace beside the rate limit, cost more upkeep than they give.
**Revisit if:** a site has no list of its newest releases, or one tracker needs polling much less often than the rest.

### A feed is paged back to a cursor
**Chose:** a poll asks for one page at a time, newest first. It stops at the cursor, at a release published before it, at an empty page, or after 20 pages (`feed_max_pages`). A first poll reads one page. Not reaching the cursor is a gap: the cursor moves to the newest release all the same, and `feed_list` says releases may have been missed until the next good poll. A release the site dates ahead of now (`FeedPage::ahead`) stops no poll and is the cursor only when there is no other; a page that ends in one already seen ends the poll. A gap that missed 2 hours or more is logged, and queues [a search of what is missing](searching.md#an-added-tracker-or-a-gap-queues-it), at most once a day.
**Over:** a fixed number of pages each poll; paging until the cursor however far.
**Because:** 20 pages are 2,000 releases where a page holds 100, and 500 where it holds 25. On a tracker that allows 120 calls an hour they are a sixth of them and take about 8 minutes, so one poll ends before the next is due. A quiet poll is then one request. The publish date stops a poll whose cursor the site has since deleted, which would otherwise read every page and open a false gap. A site that sorts by date keeps a release dated ahead on top until that date, so as the cursor it would hide every newer one below it. Polls run in a loop of their own, so one that waits on the rate limit never holds up jobs.
**Revisit if:** a site's newest list leaves out releases that its search has.

### Seen release ids are forgotten after 14 days
**Chose:** a table holds every release id a feed showed. Each poll prunes it to the last 14 days (`feed::SEEN_FOR`). It is not a setting.
**Over:** keeping them forever; judging only what is newer than the cursor.
**Because:** a busy tracker shows thousands a day, and a release older than the cursor does not come back through a feed. Pages read after a gap overlap what an earlier poll read, and the table filters those out.
**Revisit if:** feeds bring back old releases under their old names.

## Links and keys

### Links are stored with secret markers, found by value
**Chose:** as a release is parsed, each of the tracker's secret values in its link or info URL becomes a marker (`⟦access:api_key⟧`). `Access::fill` puts it back only inside the indexer's fetch. Errors and logs about a tracker go through `bowerbird_http::redact`, which removes its values first, then parameters by name.
**Over:** redacting by parameter name; keeping the raw link and hiding it wherever it is used.
**Because:** a passkey can sit in a path, a `;tp=` parameter or a magnet's `tr=`, where no name gives it away. A marker can be turned back into the key; `REDACTED` cannot. `DownloadLink` holds only the marked form, so a new place that stores or shows a link cannot leak. A marker for a value that config no longer gives is `forbidden`, so its jobs wait for the key.
**Revisit if:** a site transforms the key before it puts it in links.

### A link's query value is a key unless the adapter says it is not
**Chose:** a header's `plain_params` names the query parameters that hold no secret, such as `id`. Names match exactly as the link spells them. Every other query value must be a marker, and so must a query part with no name, a user name or password in the URL, and a magnet's `tr`. If not, the listing is dropped (`bad_link`, `bad_info_url`), and the report shows those places by name only. A magnet's `xt`, `dn` and `xl` are always plain; any other magnet parameter must be listed.
**Over:** a list of secret names, which misses the one a site invents; storing only the site's id and building the link again at the fetch, which adds a function per site; marking the unknown value and keeping it in memory, which after a restart fills a value such as `id` from another link.
**Because:** invariant 6. The safe default is the one that stores nothing an author forgot. The author learns of it at `indexer_test`. A key in a path cannot be told from a torrent's name, so only known values are found there.
**Revisit if:** a site puts a key that it never gives Bowerbird in a link's path.

### A site's own link secrets are taken from its answers
**Chose:** a header's `link_access` names values that the site puts in its links as `name=value`. Bowerbird takes them from every raw site response, then marks the response with them. They are kept per tracker, in memory alone, and cleared when the tracker's access changes. A link that needs one not seen since the start fails `unavailable`, so its job waits for the next poll or search.
**Over:** asking a person to enter them as secrets; letting `parse` hand them over; storing them.
**Because:** the site already sends them in every link, and Sonarr relies on that too. Asking for them adds a step, and a way to get it wrong. Taking them before `parse` keeps the rule that an adapter sees only markers. Every poll brings them again, so a stored copy would save little. `unavailable` keeps this wait from raising `link_refused`.
**Revisit if:** a site's answers hold the value only transformed; or a grab after a restart cannot wait for a poll, as with a feed that is off and rare searches.

### The indexer fetches its own link
**Chose:** `IndexerProtocol::fetch_link` gives the download client a torrent file or a magnet. The HTTP client follows redirects by hand:

- A hop is on the hosts, [leaves them](#a-link-with-no-key-may-leave-the-hosts) or is a magnet, and goes under the tracker's rate limit.
- Markers are filled on the first hop only.
- The tracker's Cookie header goes only to the link's own origin: the site session's, or, without a form, the one in the adapter's feed request. With a link that holds no marker, the feed request's other headers that hold one go there too. No other header goes, and none does once a hop has left the hosts.
- No `Referer` is sent anywhere.

A release whose tracker left config is refused.
**Over:** the download client getting the link itself; reqwest's own redirects; sending the feed request's key headers with every link.
**Because:** a site that wants its cookie on the download works only this way, and the keys stay with the indexer. A link that holds a key needs no header, so a site gets each key in one place. reqwest keeps custom headers across hosts, and sends the previous address, key and all, as `Referer`. Without its tracker, a marked link cannot be filled, and a job waiting for it would wait for good.
**Revisit if:** people often remove a tracker and add it back while its jobs are fetching.

### A link with no key may leave the hosts
**Chose:** a release link that holds no key, and each redirect that holds none of the tracker's secrets, may go to any host over http or https, at a public address. The rest stay on the hosts.

- **Address.** `AddressFilter` (`bowerbird-core`) holds the banned ranges, one list for public addresses alone and one for [webhooks](automations.md#a-webhook-may-go-home-and-not-to-a-link-local-address). An agent's [sign-in document](auth.md) is held to the first too. `FilteredDns` (`bowerbird-http`) puts a list on a client: it looks a name up once, refuses it if any address it gave is banned, and hands the client those addresses to connect to. An address in digits is checked before the request.
- **Key in a link.** Known values are markers, and `plain_params` covers the query. A run in the host or path that `key_runs` takes for a key counts as one.
- **Key in a redirect.** Only a value Bowerbird holds counts. The site that wrote the redirect knows any other key in it already.
- **Refused by the other host.** A 401 or 403 there refuses the release and leaves the tracker as it is: no key was sent.
- **Proxy.** With a tracker's `proxy` nothing leaves the hosts, because the proxy looks the name up and Bowerbird never sees the address.

**Over:** exact hosts for every link; each file host named in the adapter; any address, internal ones too.
**Because:** many sites keep torrent files on another host, or redirect there, and a person learned the name only from a refused release. What the rule protects is the key, and a link without one has none to lose. The public internet alone, because a hacked site could otherwise have Bowerbird call a machine at home.
**Not covered:** a machine at home with a public IPv6 address counts as public. An adapter can put what it read on a page, other than a known secret, in a link to any host.
**Revisit if:** a site puts something that only looks like a key in its links to another host.

### A fetched torrent file is checked against the listed hash
**Chose:** when a listing gives `info_hash` and the fetched file's hash differs, the release is refused (`wrong_torrent`) before the client sees it. `TorrentHashes::matches` compares them. A magnet, and a file that is no torrent, are not checked.
**Over:** comparing only v1 hashes; also checking a magnet's `xt`.
**Because:** a site may list a hybrid or v2 torrent by either hash, and libtorrent and qBittorrent show a v2 one cut short. A magnet is the listing's own link or one the site redirected to, never a file served in place of another. The client already refuses a file that is no torrent.
**Revisit if:** a site redirects a link to a magnet of another torrent.

## What a tracker is used for

### "Used for" is a list of placement rules, and a liking is two numbers
**Chose:** a tracker's `search_for` is a list of placement rules: a kind, and tags a title must all have. It narrows the kinds that its adapter's `search` lists. `film_points` and `show_points` add to the score of each release the tracker lists for that kind, and of a file it gave (BEHAVIORS 4.11). A feed's release for a title the tracker is not used for is kept as a feed reject, `passed_over`.
**Over:** a shape of rule of its own; a preference that ranks right after level; a preference inside the tie-break number; dropping such a feed release without a record.
**Because:** one shape matches one way and gets one form on the page. A number weighs against the other points on one scale. So a liked tracker wins inside a level, unless a copy elsewhere is clearly better. As a rank after level, no size, HDR or other point could outweigh it. An adapter that lists only `show` stays out of film searches with no setting. With no record, Compare would call a grab from that tracker not seen.
**Revisit if:** a tracker needs a condition that a kind and tags cannot say.

### A seeding rule lives only on its tracker
**Chose:** a tracker's `remove_seeded` is the one place a rule is stated. With none, the tracker is unmanaged. Managed needs a ratio or a seed time. `seed_time: 0s` removes at once.
**Over:** an adapter header that states its site's rule; Managed with nothing set meaning remove at once; `seeding` as the key.
**Because:** there is one place to look. An empty Managed was a switch that could empty a tracker's downloads by accident. The key names the removal: `seeding.enabled` read as if it turned seeding itself on.
**Revisit if:** people keep copying the same site's hit-and-run rule by hand.

### Where a download must finish comes from the tracker, else its adapter
**Chose:** `hit_and_run_threshold` is on both. The tracker's wins, and the adapter's stands in for an empty one, read at each round. An adapter for one site can state its rule. One that many sites share does not, because its sites differ.
**Over:** the tracker alone, as with `remove_seeded`; copying the adapter's onto a new tracker.
**Because:** the share is a fact of the site, and a person rarely knows it. When to remove a download is the person's own choice.
