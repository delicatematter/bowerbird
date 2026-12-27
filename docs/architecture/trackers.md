# Trackers at run time

This doc records what happens when Bowerbird calls a Tracker's site: what it sends, how it signs in, how often it may call, and what it does when the site says no. Read it before you change a Site request, the sign-in, a Rate limit, a Feed poll or a link fetch. A mistake here can lock or ban a person's account, or send their key to the wrong place. A test run never shows either.

What an Adapter must convert, and how one is checked, is in [indexers.md](indexers.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tracker-calls-dark.svg">
  <img src="../diagrams/tracker-calls-light.svg" alt="Before a call to a site, Bowerbird checks that the Tracker is on, that no Sign-in hold stops it, that its daily quota has calls left and that its Rate limit gives it a turn. If not, no call goes out. The site's answer then decides. A good page clears every failure of polls and searches. No answer is tried again and raises a Warning after an hour. A 429 or 503 pauses the Tracker and raises a Warning after a day. A refused key or sign-in, or a page the Adapter cannot read, makes the Tracker failing with a Warning at once.">
</picture>

Two ideas run through all of it. First, every call goes through one gate, whoever asks: a Feed poll, a search, a sign-in step or a link fetch. Second, a failure is sorted by who can fix it. A site that is down or busy fixes itself, so Bowerbird waits before it warns anyone. A refused key or a changed page needs a person, so it warns at once.

## Site requests

### A request goes to the Hosts only, with keys filled on the wire
**Chose:** Bowerbird sends every Site request itself, under these rules:

- **Hosts.** The URL's host must be in the header's `hosts` or be the host of the Tracker's `url`. Hosts match by exact name, so an Adapter also lists a site's download subdomain. A Secret may not be part of the host.
- **https.** A host is reached over https on its usual port. Plain http, or another port, works only as the Tracker's `url` has it. So a link never sends a key in clear for a site on https.
- **A Secret keeps to its address.** On the host of the Tracker's `url`, a request, session or link that carries a Secret goes only to that `url`'s scheme and port. One with none may also use https on its usual port. A site that moved from http to https therefore needs its `url` changed and its Secrets given again, as [any moved address does](secrets.md#a-moved-address-needs-its-secret-again).
- **Redirects.** None is followed; the 3xx reaches `parse`. Only a Release link is followed, by hand ([below](#the-indexer-fetches-its-own-link)).
- **Markers.** They are filled as the request leaves. Every Access value but the user name ([below](#a-user-name-stays-in-what-a-script-reads)) in the answer's status line, headers and body is marked again before `parse` sees it, whether plain, percent-encoded or escaped as JSON or HTML, by name or by number.
- **Size.** A body over the Script host's 4 MB string limit fails the request.
- **Links and names.** Both are capped and hold no control character, because qBittorrent reads each line of `urls` as a download.
- **Magnets.** Nothing fetches a magnet, but its markers are filled before the Download client announces to whatever it names. So a magnet Listing is dropped as `bad_link` unless every marker in it sits in a `tr=` tracker on the Hosts. The user name alone may also sit in `xt`, `dn` or `xl`: it can be a word of the Release's name, and those never hold a key.

**Over:** the shared client's own redirect following; giving the Adapter the values.
**Because:** a redirect could take the filled request to any host. Marking the answer means that a passkey the site puts in its links is stored as a marker. The address a host resolves to is not checked: a Tracker may sit at home, or behind a proxy that resolves for it. Over https, a name pointed at an inside machine fails the certificate check. A Tracker on plain http has no such check.
**Revisit if:** a site echoes a Secret in a form that marking does not find (next entry).

### A key is found plain or percent-encoded, never transformed
**Chose:** marking looks for each Access value as it is, and percent-encoded once or twice (`⟦access:passkey:pct⟧`).
**Over:** also its base64, base64url, hex, SHA-1 and SHA-256 forms.
**Because:** no recorded site echoes a transformed key, and each transform is one more form of marker that a stored link could carry.
**Revisit if:** a site echoes a key transformed. The key scan on fixtures is what would show it.

### A user name stays in what a Script reads
**Chose:** the value of the secret variable `username` is not marked in the answer that `parse` and `login` get, nor in a Release's name. It is marked in Recent Site responses, fixtures, links, errors and logs.
**Over:** marking it everywhere; a field by which an Adapter says so; filling markers back into a name after `parse`.
**Because:** a user name such as `film` is also a word of Release names, tags and class names. Marked there, a Release matches nothing and a page may not parse. A site shows a user name to its other members, so an Adapter gains little by it. Filling markers back would let an Adapter show a key by putting its marker in a name.
**Revisit if:** a password or key turns out to be a common word too.

### A Tracker's proxy is its own
**Chose:** a Tracker's `proxy` builds that Tracker's own HTTP client, which shares every Rate limit with the rest. Sign-in, Feed, search, link fetch and `indexer_test` all use it. An https request goes through a CONNECT tunnel, so TLS is checked end to end. The address is `http://host:port` alone. No client reads `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY`: metadata, the download client, Sonarr and Radarr always go direct.
**Over:** one proxy setting for everything; reqwest's default of reading the environment; SOCKS or an https proxy; a user and password in the address.
**Because:** one site may be reachable only through a proxy, while every other host must stay direct. The environment can only send every host through one proxy. A proxy with no credential is no Secret, so it is a plain field. A proxy that is down, or will not open the tunnel, fails at connect. The site never saw that call, so it costs no quota and no sign-in, and the error names the proxy.
**Revisit if:** a Tracker on plain http needs a proxy. reqwest sends it a plain proxy request, so a proxy's refusal there reads as the site's own 403.

### An off Tracker is left out of the Indexers
**Chose:** `enabled: false` keeps a Tracker in Config and in `tracker_list`, but leaves it out of the Indexers the engine asks. The engine then treats it as removed. It is not searched, polled or signed in to, its `indexer_failing` closes, and a chosen Release of it is refused at the grab. `indexer_test` still calls it when a person asks.
**Over:** an `enabled` check in each engine path; a grab that waits for the Tracker to come back.
**Because:** one filter where the Indexers are built covers every path that calls a site, now and later. A Tracker may stay off for good, and a Job waiting on it would hold back a Title that other Trackers have. A live test is how a person checks a site before switching it on.
**Revisit if:** switching a Tracker off and on often refuses Releases that someone wanted.

### A Tracker's state is read from what Bowerbird holds
**Chose:** `tracker_list` gives `standing`, `sign_in_hold` and `refused_until`. They come from the Site session, its stored hold, the site's last answer to a key, and the Rate limit. Settings adds the Feed's `failing`, `unanswered_since` and `worked_at`, and picks one word ([vocabulary.md](vocabulary.md), Tracker state). A session made with an older Access counts as none. So does one that a sign-in has locked.
**Over:** a test call per Tracker; one state worked out in `bowerbird-indexers`; waiting for the session's lock.
**Because:** a call made to show a page spends quota and can lock an account. The Feed lives in the engine, which the indexers crate cannot name. A sign-in holds the lock across requests and Rate limit waits, so waiting for it could stall the page for minutes.
**Revisit if:** a state needs a fact that only a call to the site gives.

## Signing in

### Bowerbird signs in with the form `login` describes
**Chose:** a header with `sign_in: [form]` wants a user name and password. With none listed, the secret `variables` are the whole sign-in: Bowerbird fills their markers, and a person fixes a wrong key on the Tracker's page.

For a form, `login` returns one request at a time. It typically gets the form for its token, posts `access("username")` and `access("password")`, and returns `()` on the redirect. Bowerbird sends each request, to the Hosts only and under the Rate limit, and holds every cookie.

- **When.** Bowerbird signs in when it has no Site session. When `parse` throws `signed_out`, it signs in again once and sends the request again. A link fetch does not sign in again, so a grab after the site ended the session fails until the next poll.
- **Proof.** `session_cookie` names the cookie that proves the sign-in. `()` signs in only if the site set it. Without a `session_cookie`, any cookie will do.
- **Cookies.** The Adapter sees each as a marker, `⟦access:session.<cookie>⟧`, filled only on its own Site requests. So a site that sets its form token as a cookie too can get it back.
- **Limit.** At most `SIGN_INS_PER_DAY` (3) a UTC day, besides the first after each start.

How a sign-in ends decides what it costs:

| What happened | Counted | Then |
|---|---|---|
| Signed in | yes, but for the first after a start | |
| Refused: `signed_out`, a 401 or 403 page, no `session_cookie` | yes | failing, and held |
| Any other end after a value of the Access left, such as a `challenge` | yes | failing, and held |
| It ended before any value of the Access left | no | no hold |
| No HTTP answer: connection, TLS, proxy or timeout | no | reads Not answering; tried at the next poll or search, at most `UNANSWERED_SIGN_INS_PER_HOUR` (4) an hour |
| Cut off by a stop or restart | no | nothing recorded |

**Over:** a cookie jar per HTTP client; letting `login` read the cookies; trying a refused sign-in again at the next poll.
**Because:**

- A jar in reqwest would follow the client, not the Tracker, and send one site's session to another site on the same host.
- An Adapter that saw a cookie could leak it into a Listing.
- Sites lock an account after a few failed sign-ins. So a wrong password is tried once, and a sign-in the site may have counted is held like a refusal.
- A second factor or a CAPTCHA asks for a person, so Bowerbird never tries one.
- The day's limit stops a site that ends every session from turning each poll into a sign-in.

A site that asks for a CAPTCHA at every sign-in gets no form. A person signs in with their own browser and pastes the cookie into a secret variable, which the Adapter sends in its Cookie header. They renew it by hand when it expires, so it is only for a site with no other way in.

`sign_in` stays a list because stored Adapters hold one ([rust.md](../conventions/rust.md#stored-records)).
**Revisit if:** a site sets its session through script on the page, or needs a field that `login` cannot see, such as a token worked out in JavaScript.

### A Sign-in hold is stored, and only a person ends it
**Chose:** a held form sign-in is stored in `indexer_sign_in_hold`: since when, why, and the error that calls fail with. Why is `refused`, or `unexpected` for an answer that is no sign-in. An older build's `unanswered` is lifted at the first use. A hold ends in one of two ways:

- `sign_in_hold_clear`, which is Clear hold on the Tracker's page. It is logged with its Caller and signs in nothing itself. The next poll or search signs in once.
- A change of the Tracker's Access, even one made while Bowerbird was stopped. The record keeps an Argon2 hash of the Access it was made with. A hash that cannot be read counts as another Access.

A Tracker that is removed and added back with the same id and Access is still held.
**Over:** a hold that expires; one in memory alone; a field on the `indexer_rate_limit` record; a plain SHA-256 of the Access.
**Because:** a hold that expires, or that a restart lifts, posts a wrong password again and again, which is how sites lock accounts. No answer is no refusal: holding it would stop a Tracker for good because its proxy was down for a moment. The Rate limit record is written by `bowerbird_http`, which knows nothing of holds, and a Tracker can be held before that row exists. A fast hash of a password is cheap to guess from a copy of the database. Argon2 costs tens of milliseconds, paid when a hold is made and once per held Tracker after a start.
**Revisit if:** an Access must be compared on every call, where that cost would show.

### A Site session lives in memory alone
**Chose:** the cookies of a form sign-in live in `SiteSessions`, per Tracker, and nowhere else. After a start, the first call that needs the Tracker signs in under the session's lock. Calls that wait on the lock share that one sign-in.
**Over:** the cookies sealed in the store across a restart.
**Because:** every start signs in from scratch, so no session outlives the process. The day's limit still bounds what restarts cost a site. A row in which an older build sealed cookies is never opened for them, and the next count replaces it.
**Revisit if:** a site locks accounts that sign in once per start.

### The day's sign-ins are stored before the sign-in
**Chose:** the count is stored before its sign-in is sent. One that cannot be stored fails the call. It sits as plain text in the `indexer_site_session` row, beside an empty cookie jar sealed with the Access.
**Over:** a table of its own; the count inside the seal; logging the failure and signing in anyway.
**Because:** the limit is a promise to the site, so a sign-in that Bowerbird could forget at a restart is one it must not make. The seal opens only with the same Access, so a count made with another password goes with it.
**Revisit if:** a site counts sign-ins per account across password changes.

### The first sign-in after a start is not counted
**Chose:** the first sign-in after a start uses none of the day's three. Every later one in the run does. Once the three are spent, a start signs in nothing until 00:00 UTC.
**Over:** counting every sign-in; counting only those for sessions the site ended, which means keeping the cause of each.
**Because:** the limit guards against a site that ends every session. When every sign-in counted, a few restarts locked Trackers out with sessions the site had never ended. With one free per start, such a site sees three a day plus one per start until the three are spent, then none.
**Revisit if:** a site locks an account for the sign-ins that a burst of restarts makes.

## When a Tracker fails

### One rule for when a Tracker is failing
**Chose:** the four causes below. A failing Tracker has one `indexer_failing` Warning with the latest failure's message, and `bowerbird_indexer_failing` is 1. A new cause also brings back a dismissed Warning; new words alone do not. The Warning closes when the failure clears, or when the Tracker leaves Config.

| Cause | When | Raised by | Jobs wait for links | Cleared by |
|---|---|---|---|---|
| `refused` | the Adapter's `signed_out` or `challenge`; a challenge page; a 401 or 403 page, also in a sign-in step; the day's sign-ins spent | a Feed poll or search | yes | a good poll or search, or a grab |
| `changed` | the Adapter's `changed`; its own error (a Rhai error, a limit hit, a page of the wrong shape, a request off its hosts, a Feed not newest first); any other 4xx page but 408 and 429 | a Feed poll or search | no | a good poll or search |
| `mostly_dropped` | more than half of a page's Listings dropped (`MOSTLY_DROPPED`) | a Feed poll or search | no | a good poll or search |
| `link_refused` | a 401 or 403 on a Release link that is no challenge page | a grab | yes | a grab |

**Over:** the Feed's `error` alone; a Warning per failed poll.
**Because:** each cause needs a person, and comes back on every call until it is fixed. With no grab due, nobody would hear of it otherwise. A site that is only down (a 5xx, a timeout, a 408) fixes itself, even when the Adapter cannot read its error page. A poll asks for no link, so it cannot clear `link_refused`. `changed` and `mostly_dropped` ride on `OperationError::indexer_failing`, not on new `ErrorKind`s. To every other surface they are `unavailable`, and only the engine acts on the cause.
**Revisit if:** an Adapter's Feed fails while its search works, which flips the Warning on each; or a site signs out its Feed while its links still work.

### A link refused with 401 or 403 is the Tracker failing
**Chose:** `forbidden` from the link fetch is `link_refused`. The Job waits, the Feed's `failing` shows why, and Jobs from that Tracker try again ten minutes later.
**Over:** refusing the Release, as every other 4xx does; storing it in the Feed's own `error`.
**Because:** a wrong or expired key would refuse every Release from that Tracker in turn, and fixing the key would not bring them back. A Feed can still work while links are refused, so this must not count as a failed Feed.
**Revisit if:** a site answers 403 for one Release that it holds back, not for a bad key.

### A 4xx page is an answer
**Chose:** when `parse` throws nothing typed, or only `site_said`, the page's 4xx decides, as in the table. A 401 or 403 reads as `signed_out`: a form session signs in again once, and a key Tracker reads Unauthorized. The Adapter's own `signed_out`, `challenge` and `changed` still win. A sign-in step on a page that is not 2xx reads the same way, and there a 401 or 403 is held.
**Over:** trusting `site_said` on any status; asking each Adapter to sort 4xx itself.
**Because:** the shipped Adapters throw `site_said` on any status but 200. So a 404 after a site moved read as an outage, which nobody but a person can fix. 408 and 429 are the site asking for patience.
**Revisit if:** a site answers a 4xx for an outage, such as 404 during maintenance.

### A challenge page is no refused key
**Chose:** a page with the header `cf-mitigated: challenge` is a challenge page, whatever its status (`bowerbird_http::is_challenge`). It comes before the status rule above.

- A Feed or search page reads as `challenge`, unless the Adapter threw something typed. A form session is not signed in again, and a key Tracker does not read Unauthorized.
- A sign-in step stops there. It is held only once the Access went out.
- A Release link, a metadata source or Sonarr that answers one is down (`HttpError::Challenge`).

**Over:** reading the page's body for signs of one; leaving it to each Adapter.
**Because:** Cloudflare sends a challenge as a 403, which read as a refused key. Signing in again then cost one of the day's sign-ins and ended in a hold. Cloudflare names a challenge in this header ([Detect a Challenge Page response](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/)), so one check covers every Adapter. A challenged Feed or search comes back every poll, so it raises the `refused` Warning. A link is tried again as down, because the same site's pages already raise that Warning.
**Revisit if:** a site's check in front sends no such header.

### An hour with no answer is one Warning
**Chose:** a Feed poll or search that fails `unavailable`, with no failing cause and no Rate limit wait, went unanswered. The first one stores `unanswered_since`, for a Tracker with a Feed or without, and the row reads Not answering at once. A failure an hour or more later (`UNANSWERED_FOR`) raises one `tracker_unavailable`. Any answer clears both: a page, a link, or a failure with a cause.
**Over:** a Warning at the first failure; a setting for the hour; reading only the Feed's last poll.
**Because:** a site down for minutes fixes itself. A night of reset connections does not, and nobody would hear of it. An hour spans several Feed polls. Only searches call a Tracker with no Feed, so they must count the same. The check runs at a failure, so a rarely searched Tracker warns at its next failed search.
**Revisit if:** a Tracker is searched so rarely that the Warning comes too late to matter.

### A day of being asked to wait is the same Warning
**Chose:** when a site asks to wait (a 429, a 503, or the pause after one), the first time stores `refused_since`. One a day or more later (`REFUSED_FOR`) raises the same `tracker_unavailable`, and sets `unanswered_since` to that first time. Any answer clears both. A spent daily quota stores nothing. A Feed poll that meets a pause waits: `feed_list` shows `waits_until` and no `error`.
**Over:** a second kind of Warning; the hour of an unanswered Tracker; a timer that looks at waiting Tasks.
**Because:** a waiting search is no failure, so a Tracker with no Feed that answered 503 for days told nobody. Sites slow callers down for hours and then recover, so an hour is too soon. A waiting search asks again at most an hour after each refusal, so checking then is soon enough. The quota resets by itself.
**Revisit if:** a site is known to slow callers for longer than a day.

## Rate limits and quotas

### Rate limits live in the HTTP client, and a Tracker's is stored ahead
**Chose:** the shared `HttpClient` holds a token bucket per service. For a Tracker, the next due time, the pause and the daily count are also stored in `indexer_rate_limit`:

- The row is written up to 5 calls ahead, at most the Tracker's `at_once`. It is written before a call goes, and only once a call passes what is stored.
- A save keeps the later value of each field.
- A clean stop stores the exact state in place of the one written ahead, and no turn is given after it.
- A restart reads the row at the Tracker's next call or `tracker_list`.
- A save that fails is logged, and calls go on under the limit in memory.
- A row that cannot be read refuses the Tracker's calls.

Metadata sources and Import sources stay in memory. A site's Retry-After is obeyed for at most an hour.
**Over:** memory alone; a write on every call; a write only at shutdown or on a timer.
**Because:** a site counts what it was sent, not what Bowerbird remembers. Without the row, a restart would send a new burst and start the day's count again. Writing ahead costs one small write per 5 calls. A crash can then cost up to 5 calls, but never grant one. A write only at shutdown or on a timer loses everything in a crash. Going on without a readable row would grant what the row exists to prevent. A save rebuilds the Indexers, and `indexer_test` builds its own, so only the shared client sees every call. The hour's cap stops a far-off Retry-After from silencing a Tracker for days, and one call an hour is still polite.
**Revisit if:** several Bowerbird processes share one account, since each reads the row once; or crashes are so frequent that 5 calls each matter to a small `daily`.

### A daily quota resets at 00:00 UTC and refuses at once
**Chose:** `rate_limit.daily` (`100/d`) counts a Tracker's calls of every kind from 00:00 UTC: Feed, search, sign-in and each hop of a link. Once it is spent, a call fails at once and says when it resets. A Feed that meets it waits: `quota_resets_at` in `feed_list` and on the `new_releases` run, and no `error`. `tracker_list` gives `used`, `reserved`, `left`, `kept_for_feed` and `resets_at`.
**Over:** a rolling 24 hours; queueing the call until the reset.
**Because:** a fixed reset needs one count and one day number. A rolling day would need a time for every call. A wait of hours would hold up a poll or a round that has other work, and both already try again on their own.
**Revisit if:** a site counts a rolling day and Bowerbird runs close to its quota. Until then, set `daily` one `at_once` below the site's number.

### Searches leave a Feed its share of the quota
**Chose:** a search's calls, its sign-in too, go through `HttpClient::search_turn`. It refuses once the calls left are only the Feed's share. The share is the polls still to come before 00:00 UTC, times the pages the last poll read. It is counted as the turn is given, so searches at the same moment cannot eat into it. Feed polls and link fetches may use any call left. The share is 0 while `new_releases` or `check_new_releases` is off, and when a whole day's polls would need the whole quota.
**Over:** counting the most pages a poll may read; a setting for the share; two quotas.
**Because:** a missed poll loses new Releases, while a search can wait. The last poll's pages are the best guess for the next. The most a poll may read is 20 pages, or 1,920 calls a day at one poll per 15 minutes, so a quota of 600 would never search. And a quota too small for a day's polls would otherwise stop every search, every day.
**Revisit if:** polls often read more pages than the one before, so a day's last polls still wait.

### A search held back by limits waits as a Task
**Chose:** `search_wait` says why a Tracker takes no search now, and until when: a pause, a turn past the longest wait, or a spent quota. A Job that no Tracker took ends canceled, and one that some took ends as usual. What is left, the Parts and the Trackers still to ask, goes on the Title's `title.search` Task, in the transaction that ends the Job. The Task stays queued with `waits`. The queue skips it and reads the waits again when the first one ends, at most a minute apart. A site's 503 with no Retry-After pauses a Tracker as a 429 does. Pauses in a row double, from a minute to an hour.
**Over:** the Job running until the Tracker answers; a new Job state; failing, and leaving it to the Schedules.
**Because:** a running Job holds its Parts, so a Feed's Release could not start one, and what the other Trackers found would wait. The queue already survives a restart, shows on every page and can be canceled. No Schedule would search for it again.
**Revisit if:** a search waits for days on one Tracker while the others could be asked again.

### One search at a time waits at a Tracker
**Chose:** each Tracker has a line of waiting searches. One holds the turn, and the turn goes round the Titles that wait.
**Over:** letting every search queue in the Rate limit.
**Because:** the Rate limit then never queues more than one search, so no search waits past its limit of 5 minutes. One Title's many searches cannot hold back another Title's one.

### A call that never reaches the site spends no quota
**Chose:** a request that fails to connect (DNS, refused, connect timeout, TLS) gives its charge back to the day's quota. So does a call dropped by a pause while it waits its turn. Its turn stays spent. Any answer counts, even a 5xx.
**Over:** counting every turn.
**Because:** otherwise a site out of reach uses up its quota on calls it never saw, and stays refused for the rest of the day once it is back. With the turn still spent, it is not asked faster.
**Revisit if:** a site counts a connection that failed in TLS.

### After a crash, calls charged ahead read as `reserved`
**Chose:** the row also keeps `quota_made`, the calls really made by that write. After a crash, `used` is that count and `reserved` is the rest of the charge. Both count against `left`. The Tracker's page says "lost to a crash". A clean restart reserves none, but keeps what a crash that day reserved.
**Over:** showing the whole charge as `used`; a write on every call.
**Because:** the charge must stay, since a restart never grants a call. But a reader must not be told of calls that never happened. A call made after the last write is not in the row and reads as reserved, so `used` plus `reserved` never misses one.
**Revisit if:** someone needs the exact count across a crash in mid-burst.

## Feeds

### Every Adapter has a Feed, and the Tracker turns it off
**Chose:** every Adapter must have `feed_request`. A Tracker's `check_new_releases: false` turns its Feed off, and then only an ask or a Part's first search reaches it ([searching.md](searching.md)). The `new_releases` Schedule and the Rate limit set the pace.
**Over:** a header `feed` that excuses an Adapter from `feed_request`; an interval per Tracker.
**Because:** every site read so far lists its newest first. Two switches for one Feed, and a second pace beside the Rate limit, cost more upkeep than they give.
**Revisit if:** a site has no list of its newest Releases, or one Tracker needs polling much less often than the rest.

### A Feed is paged back to a Cursor
**Chose:** a poll asks for one page at a time, newest first. It stops at the Cursor, at a Release published before it, at an empty page, or after 20 pages (`feed_max_pages`). A first poll reads one page. Not reaching the Cursor is a Gap: the Cursor moves to the newest Release all the same, and `feed_list` says Releases may have been missed until the next good poll. A Release the site dates ahead of now (`FeedPage::ahead`) stops no poll and is the Cursor only when there is no other; a page that ends in one already seen ends the poll. A Gap that missed 2 hours or more is logged, and queues [a search of what is missing](searching.md#an-added-tracker-or-a-gap-queues-it), at most once a day.
**Over:** a fixed number of pages each poll; paging until the Cursor however far.
**Because:** 20 pages are 2,000 Releases where a page holds 100, and 500 where it holds 25. On a Tracker that allows 120 calls an hour they are a sixth of them and take about 8 minutes, so one poll ends before the next is due. A quiet poll is then one request. The publish date stops a poll whose Cursor the site has since deleted, which would otherwise read every page and open a false Gap. A site that sorts by date keeps a Release dated ahead on top until that date, so as the Cursor it would hide every newer one below it. Polls run in a loop of their own, so one that waits on the Rate limit never holds up Jobs.
**Revisit if:** a site's newest list leaves out Releases that its search has.

### Seen Release ids are forgotten after 14 days
**Chose:** a table holds every Release id a Feed showed. Each poll prunes it to the last 14 days (`feed::SEEN_FOR`). It is not a setting.
**Over:** keeping them forever; judging only what is newer than the Cursor.
**Because:** a busy Tracker shows thousands a day, and a Release older than the Cursor does not come back through a Feed. Pages read after a Gap overlap what an earlier poll read, and the table filters those out.
**Revisit if:** Feeds bring back old Releases under their old names.

## Links and keys

### Links are stored with Secret markers, found by value
**Chose:** as a Release is parsed, each of the Tracker's secret values in its link or info URL becomes a marker (`⟦access:api_key⟧`). `Access::fill` puts it back only inside the Indexer's fetch. Errors and logs about a Tracker go through `bowerbird_http::redact`, which removes its values first, then parameters by name.
**Over:** redacting by parameter name; keeping the raw link and hiding it wherever it is used.
**Because:** a passkey can sit in a path, a `;tp=` parameter or a magnet's `tr=`, where no name gives it away. A marker can be turned back into the key; `REDACTED` cannot. `DownloadLink` holds only the marked form, so a new place that stores or shows a link cannot leak. A marker for a value that Config no longer gives is `forbidden`, so its Jobs wait for the key.
**Revisit if:** a site transforms the key before it puts it in links.

### A link's query value is a key unless the Adapter says it is not
**Chose:** a header's `plain_params` names the query parameters that hold no secret, such as `id`. Names match exactly as the link spells them. Every other query value must be a marker, and so must a query part with no name, a user name or password in the URL, and a magnet's `tr`. If not, the Listing is dropped (`bad_link`, `bad_info_url`), and the report shows those places by name only. A magnet's `xt`, `dn` and `xl` are always plain; any other magnet parameter must be listed.
**Over:** a list of secret names, which misses the one a site invents; storing only the site's id and building the link again at the fetch, which adds a function per site; marking the unknown value and keeping it in memory, which after a restart fills a value such as `id` from another link.
**Because:** invariant 6. The safe default is the one that stores nothing an author forgot. The author learns of it at `indexer_test`. A key in a path cannot be told from a torrent's name, so only known values are found there.
**Revisit if:** a site puts a key that it never gives Bowerbird in a link's path.

### A site's own link secrets are taken from its answers
**Chose:** a header's `link_access` names values that the site puts in its links as `name=value`. Bowerbird takes them from every raw Site response, then marks the response with them. They are kept per Tracker, in memory alone, and cleared when the Tracker's Access changes. A link that needs one not seen since the start fails `unavailable`, so its Job waits for the next poll or search.
**Over:** asking a person to enter them as Secrets; letting `parse` hand them over; storing them.
**Because:** the site already sends them in every link, and Sonarr relies on that too. Asking for them adds a step, and a way to get it wrong. Taking them before `parse` keeps the rule that an Adapter sees only markers. Every poll brings them again, so a stored copy would save little. `unavailable` keeps this wait from raising `link_refused`.
**Revisit if:** a site's answers hold the value only transformed; or a grab after a restart cannot wait for a poll, as with a Feed that is off and rare searches.

### The Indexer fetches its own link
**Chose:** `IndexerProtocol::fetch_link` gives the Download client a torrent file or a magnet. The HTTP client follows redirects by hand:

- Every hop is on the Hosts or is a magnet, and goes under the Tracker's Rate limit.
- Markers are filled on the first hop only.
- The Tracker's Cookie header goes only to the link's own origin: the Site session's, or, without a form, the one in the Adapter's Feed request. With a link that holds no marker, the Feed request's other headers that hold one go there too. No other header goes.
- No `Referer` is sent anywhere.

A Release whose Tracker left Config is refused.
**Over:** the Download client getting the link itself; reqwest's own redirects; sending the Feed request's key headers with every link.
**Because:** a site that wants its cookie on the download works only this way, and the keys stay with the Indexer. A link that holds a key needs no header, so a site gets each key in one place. reqwest keeps custom headers across hosts, and sends the previous address, key and all, as `Referer`. Without its Tracker, a marked link cannot be filled, and a Job waiting for it would wait for good.
**Revisit if:** people often remove a Tracker and add it back while its Jobs are fetching.

### A fetched torrent file is checked against the listed hash
**Chose:** when a Listing gives `info_hash` and the fetched file's hash differs, the Release is refused (`wrong_torrent`) before the client sees it. `TorrentHashes::matches` compares them. A magnet, and a file that is no torrent, are not checked.
**Over:** comparing only v1 hashes; also checking a magnet's `xt`.
**Because:** a site may list a hybrid or v2 torrent by either hash, and libtorrent and qBittorrent show a v2 one cut short. A magnet is the Listing's own link or one the site redirected to, never a file served in place of another. The client already refuses a file that is no torrent.
**Revisit if:** a site redirects a link to a magnet of another torrent.

## What a Tracker is used for

### "Used for" is a list of Placement rules, and a liking is two numbers
**Chose:** a Tracker's `search_for` is a list of Placement rules: a Kind, and Tags a Title must all have. It narrows the Kinds that its Adapter's `search` lists. `film_points` and `show_points` add to the score of each Release the Tracker lists for that Kind, and of a file it gave (BEHAVIORS 4.11). A Feed's Release for a Title the Tracker is not used for is kept as a Feed reject, `passed_over`.
**Over:** a shape of rule of its own; a preference that ranks right after Level; a preference inside the tie-break number; dropping such a Feed Release without a record.
**Because:** one shape matches one way and gets one form on the page. A number weighs against the other points on one scale. So a liked Tracker wins inside a Level, unless a copy elsewhere is clearly better. As a rank after Level, no size, HDR or other point could outweigh it. An Adapter that lists only `show` stays out of film searches with no setting. With no record, Compare would call a grab from that Tracker not seen.
**Revisit if:** a Tracker needs a condition that a Kind and Tags cannot say.

### A seeding rule lives only on its Tracker
**Chose:** a Tracker's `seeding` is the one place a rule is stated. With none, the Tracker is Unmanaged. Managed needs a ratio or a seed time. `seed_time: 0s` removes at once.
**Over:** an Adapter header that states its site's rule; Managed with nothing set meaning remove at once.
**Because:** there is one place to look. An empty Managed was a switch that could empty a Tracker's downloads by accident.
**Revisit if:** people keep copying the same site's hit-and-run rule by hand.

### Where a download must finish comes from the Tracker, else its Adapter
**Chose:** `hit_and_run_threshold` is on both. The Tracker's wins, and the Adapter's stands in for an empty one, read at each round. An Adapter for one site can state its rule. No shipped one does, because its sites differ.
**Over:** the Tracker alone, as with `seeding`; copying the Adapter's onto a new Tracker.
**Because:** the share is a fact of the site, and a person rarely knows it. When to remove a Download is the person's own choice.
