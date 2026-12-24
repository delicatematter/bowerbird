# Add an Adapter

This page takes an agent from a site Bowerbird does not know to a working Tracker. Follow it when no Adapter in `adapter_list` fits the site. You need a Token and the operations, and no new build of Bowerbird. A step skipped here shows up later, as a Tracker that fails or finds nothing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/add-adapter-dark.svg">
  <img src="diagrams/add-adapter-light.svg" alt="Seven steps: read the contract, write the Adapter, check it on recorded answers, set the Secrets, test one page live, save, and watch the first Feed poll. If one fails, its answer says what is wrong: fix it and check again.">
</picture>

An Adapter converts; Bowerbird does the rest. The Adapter describes each request and turns the site's answer into Listings. Bowerbird sends the requests, holds the keys, and keeps to the Rate limit. Steps 1 to 3 call no site. Step 5 calls it for one page. Nothing polls the site until step 6 saves.

Every JSON block below is the input of the operation named above it, or its answer. `ADAPTER` stands for the Adapter of step 2, sent as JSON. A test, [`adding_an_adapter.rs`](../crates/bowerbird/src/adding_an_adapter.rs), runs the blocks in order against a site of its own, so this page stays true.

## 1. Read the contract

Call `adapter_contract`. It gives the functions an Adapter defines, what each gets and returns, the host functions it can call, the failures it throws, the limits, and the schema of the header.

First look in `adapter_list` for one that fits the site: an Adapter serves any number of Trackers. `adapter_contract` with `{"adapter": "<id>"}` gives that Adapter alone: its Config item (`item`), its fixtures, its check and the Trackers that use it. Step 2 has a whole Adapter for a JSON API. To learn from another, read `unit3d` for a larger JSON API, or `torznab` for XML. Add `"text": true` to get either answer as one Markdown document, with the comments of a shipped Adapter.

Setup adds the six below.

| Adapter | For | What to know |
|---|---|---|
| Torznab | A site or indexer manager with a Torznab address | The URL is the address up to its last part, and `path` that last part, most often `api`. For Prowlarr, set `prowlarr.url` and `prowlarr.api_key` instead, with its redirect option off. Jackett: `<address>/api/v2.0/indexers/<name>/results/torznab/`. |
| UNIT3D | A site that runs UNIT3D | Needs the API key and the RSS key, which the site puts in its links. |
| NexusPHP | A site that runs NexusPHP 1.9 or later | Needs an API token with the `torrent:list` ability, and the passkey, which the site must take in its links. A site that hides its API does not work. |
| Arcadia | A site that runs Arcadia | Needs an API key with the Torrents scope. Arcadia has not released its 1.0.0: the Adapter is written against commit [`5707ce2`](https://github.com/Arcadia-Solutions/arcadia/tree/5707ce2) of its API, and a later change may break it. |
| RSS Feed | A site that gives each member an RSS feed with a key in its address | Brings the newest Releases only: it has no search. Needs the feed's address, with download links, and the key in it by itself. |
| RSS Feed with Search | A site that runs NexusPHP up to 1.9.6 | Needs the same as RSS Feed, and can also be searched. Later versions ignore the search and send their newest Releases. For those, use RSS Feed. |

Each site numbers its own categories. UNIT3D and NexusPHP ask for them, with the software's own numbers as the default.

## 2. Write the Adapter

The example is a made-up site with a JSON API and a key. `GET api/torrents?page=1` lists its newest torrents, with the key in a header. `q` or `imdb` searches. A wrong key answers 401.

An Adapter is one `adapter` Config item: a header of data, and its Script, the Rhai `source`.

<!-- example: adapter -->
```yaml
name: Example Tracker
url: https://tracker.example/
variables:
  - name: api_key
    label: API Key
    secret: true
  - name: key_header
    label: Key Header Name
    help: The header the site reads its key from.
    example: x-api-key
plain_params: [id]
search: [film, show]
source: |
  fn feed_request(feed) {
      torrents(feed, #{})
  }

  fn search_request(query) {
      let ask = #{ q: query.name };
      let tag = episode_tag(query);
      if tag != () {
          ask.q += " " + tag;
      } else if query.ids.imdb_id != () {
          ask = #{ imdb: query.ids.imdb_id };
      }
      torrents(query, ask)
  }

  fn torrents(input, ask) {
      let page = input.next ?? 1;
      ask.page = page;
      let headers = #{};
      headers[input.variables.key_header] = access("api_key");
      #{
          url: url(input.url, "api/torrents", ask),
          headers: headers,
          state: page,
      }
  }

  fn parse(response) {
      if response.status == 401 {
          throw signed_out("the key was refused");
      }
      if response.status != 200 {
          throw site_said("HTTP " + response.status);
      }
      let page = response.json();
      if type_of(page) != "map" || type_of(page.torrents) != "array" {
          throw changed("no torrents list");
      }
      let base = response.url.split("api/")[0];
      let listings = [];
      for row in page.torrents {
          listings.push(#{
              name: row.name,
              link: url(base, "download", #{ id: row.id, key: access("api_key") }),
              site_id: row.id,
              bytes: row.size,
              seeders: number(row.seeders),
              leechers: number(row.leechers),
              published_at: from_unix(row.added),
              ids: #{ imdb_id: row.imdb },
          });
      }
      #{ listings: listings, next: if response.state < page.pages { response.state + 1 } }
  }
```

`variables` is what differs from one Tracker to the next: its keys, and here the header's name. So a second site of the same kind needs only a Tracker. Each variable is a row on the Tracker's page:

| Key | What it says |
|---|---|
| `name` | How the Script and the Tracker name it: lowercase letters, digits and `_`. |
| `label` | What the page calls it. |
| `help` | One line of help. |
| `secret` | A key or password. The Tracker names its Secret, and the Script gets a marker. |
| `optional` | A Tracker may leave it out. The Script then gets `()`. |
| `choices` | The only values it takes, as a list. |
| `default` | The value when a Tracker gives none. |
| `example` | A value of the right form. The empty field shows it, and a check on recorded answers uses it. |
| `found` | The site tells it, so no page asks for it. It needs a `default`. |

A plain variable needs one of `optional`, `choices`, `default` or `example`. A secret one takes no `choices` or `default`. There is no other type: the Script splits a list, `"a,b".split(",")`, and reads a number with `number()`.

A `found` variable is what the site can say of itself, such as which ids it searches by. With one, the Script defines `capabilities_request`, which gets what `feed_request` gets. `parse` answers it with `#{ listings: [], found: #{ film_by: "IMDb id" } }`. Bowerbird asks before the first search of a day. A value the site does not tell stays the Tracker's own, else the `default`. `torznab` does this.

What is easy to miss:

- Every function gets the Tracker's values in `variables`. A secret one there, or `access("api_key")`, is a marker. Bowerbird puts the key in as the request leaves. In the answer it puts the marker back before `parse` sees it, but for the user name (below).
- The variable `username` is the one Secret whose value `parse` and `login` read in an answer as it is: a short user name is often part of Release names. `indexer_response` and a kept fixture hold its marker.
- A site that shows only "2 hours ago" is read with `response.ago(text)`, which counts back from `received_at`, when the answer came.
- The Script's own functions see only what they are passed: hand `variables` on.
- A request's `state` comes back as `response.state`. `next` comes back to `feed_request` or `search_request` as `next` for the following page.
- A Feed page lists the newest first, and each Listing has a `published_at`. A poll stops at the newest Release it saw last time.
- A link's query values are markers, or are named in `plain_params`. Any other value drops the Listing, so a key can never be stored.
- A Category that states the audio language, such as a dubbed one, sets the Listing's `language`. A Release holds it beside the languages its name states.
- Where the site marks a dub but does not say the original is there too, the header's `added_dub` names that language. A Release stating it alone, by name or Category, holds the original too.
- Throw a failure when the page is not a list of torrents. The contract says how Bowerbird reads each failure.

## 3. Check on a recorded answer

`adapter_check` with `adapter` and `responses` runs `parse` on answers you hand it. It calls no site. First it checks the header as a save does, and that the source compiles and defines the functions the header calls for. A problem there runs nothing.

<!-- example: adapter_check -->
```json
{
  "adapter": ADAPTER,
  "responses": [{
    "function": "feed_request",
    "response": {
      "status": 200,
      "url": "https://tracker.example/api/torrents?page=1",
      "headers": {"content-type": "application/json"},
      "body": "{\"page\": 1, \"pages\": 2, \"torrents\": [{\"id\": 102, \"name\": \"Made.Up.Show.S01E02.1080p.WEB-DL-NOONE\", \"size\": 1503238553, \"seeders\": 12, \"leechers\": \"3\", \"added\": 1797129580, \"imdb\": null}, {\"id\": 101, \"name\": \"Made Up Film 2024 2160p WEB-DL-NOONE\", \"size\": 9663676416, \"seeders\": 40, \"added\": 1797129400, \"imdb\": \"tt0000001\"}]}",
      "state": 1
    }
  }]
}
```

The answer, cut to what matters here:

<!-- example: adapter_check answer -->
```json
{
  "passes": true,
  "problems": [],
  "total": 0,
  "responses": [{
    "function": "feed_request",
    "yields": {
      "listings": [
        {
          "name": "Made.Up.Show.S01E02.1080p.WEB-DL-NOONE",
          "link": "https://tracker.example/download?id=102&key=⟦access:api_key:pct⟧",
          "leechers": 3,
          "published_at": "2026-12-13T02:39:40Z"
        },
        {
          "name": "Made Up Film 2024 2160p WEB-DL-NOONE",
          "leechers": null,
          "ids": {"imdb_id": "tt0000001"}
        }
      ],
      "next": 2,
      "dropped": {}
    }
  }]
}
```

`:pct` on a marker means the key goes in percent-encoded. A thrown failure comes back as `{"failure": "changed"}`. The Script's own error comes back as `error`, with its line.

Each answer should yield a page with at most half its Listings dropped, or for `login` no failure. One that does not is a problem, and `passes` is false. A problem says where it is: `source:41:17` with the `line` as written, `header.hosts.0`, or `response 0`. It says what was expected and what came back, and the first dropped Listing's field. For a thrown failure, `message` beside `yields` has the Script's words. The first 20 are listed; `total` counts them all.

`requests` builds a Site request and sends none: `{}` for the Feed's, `{"query": ...}` for a search's, as in step 5. `next` asks for a later page. Each comes back under the answer's `requests`. One that could not be sent is a problem at `request 0`.

## 4. Set the Secrets

A Tracker names its Secrets under `tracker.<its id>.`. Any other name is refused. A value is never shown again.

<!-- example: settings_save secrets -->
```json
{"secrets": {"tracker.example.api_key": "made-up-key"}}
```

## 5. Test live, one page

`indexer_test` with `indexer_id`, `adapter` and `tracker` calls the site for a Tracker that is not saved yet. It reads one page: the Feed's first with `feed: true`, or a search's with `query`. With `look` it [gets any page](#look-at-a-page-before-there-is-an-adapter). `indexer_id` is the Tracker's id. The call waits for that id's Rate limit and counts against its daily quota, as a saved Tracker's would.

A saved Secret goes only where its saved Tracker does. For a Tracker not saved yet, or an Adapter with a new host, give the values in `secrets`: they serve this call alone. Or save first (step 6), and test with `indexer_id` alone.

<!-- example: indexer_test live -->
```json
{
  "indexer_id": "example",
  "adapter": ADAPTER,
  "tracker": {
    "adapter": "example",
    "url": "https://tracker.example/",
    "variables": {"key_header": "x-api-key"},
    "api_key": "tracker.example.api_key"
  },
  "secrets": {"tracker.example.api_key": "made-up-key"},
  "feed": true
}
```

A `query` for a Kind the header's `search` does not list is refused. The answer lists the Releases found, and each Listing with the fields it gave or why it was dropped. Then `indexer_response` shows what was sent and what came back, keys as markers:

<!-- example: indexer_response -->
```json
{"indexer_id": "example"}
```

### Look at a page before there is an Adapter

An agent without a browser sees the site's pages this way, before it writes `parse`:

<!-- example: indexer_test look -->
```json
{
  "indexer_id": "example",
  "look": "",
  "tracker": {"adapter": "example", "url": "https://tracker.example/"}
}
```

`look` gets one page of the site: its path after the Tracker's `url`, or `""` for the front page. The Tracker needs no Adapter yet. When its `adapter` names one that does not exist, the site answers as it does to a stranger. With an Adapter that signs in, the look is signed in too. A look reads nothing from the page, so `indexer_test` answers no Releases. It waits for the Rate limit and counts against the daily quota, reaches only the site itself, and follows no redirect.

`indexer_response` shows the page: status, headers and body. It holds the last 4 answers, `responses[0]` the newest, and all of them together can be very long. `index` gives one alone, 0 the newest. `offset` and `length` give a part of each body, counted in characters. `"length": 0` gives the status and headers without a body.

<!-- example: indexer_response part -->
```json
{"indexer_id": "example", "index": 0, "length": 20000}
```

### Keep what came back

Each entry of `indexer_response` can go into `responses` in step 3. Keep a few that matter as fixtures once the Adapter is saved (step 6): a full page, an empty search, a refused key. The next fix is then tested on what the site really says.

## 6. Save

Save the Adapter and the Tracker that uses it in one `settings_save`. Both apply at once, or neither does. A Tracker's `name` is what pages call it, and a new one needs it. A second site on the same Adapter is one more Tracker with its own id.

<!-- example: settings_save -->
```json
{"config": [
  {"kind": "adapter", "id": "example", "item": ADAPTER},
  {"kind": "tracker", "id": "example", "item": {
    "name": "Example",
    "adapter": "example",
    "url": "https://tracker.example/",
    "variables": {"key_header": "x-api-key"},
    "api_key": "tracker.example.api_key"
  }}
]}
```

`adapter_list` now shows the Adapter and who saved it.

- **To change an Adapter**, one from setup too, send it whole again.
- **To remove it**, send `"item": null`.
- **When a Tracker no longer fits** a changed or removed Adapter, the save is refused and names that Tracker. Change or remove the Tracker in the same save.
- **A new version of Bowerbird** changes no saved Adapter. `differs_from_shipped` says that one is not what Bowerbird ships, and `not_in_config` lists the shipped ones that are missing. `adapter_contract` with `{"shipped": "<id>"}` gives either as `shipped_item`, to save under that id.

An Adapter states no seeding rule. A Listing that fills `seed_rule` fails the page, and the Tracker is failing (`changed`). The Tracker's `seeding` says when Bowerbird removes its downloads. Without it, the Tracker is Unmanaged: Bowerbird never removes them.

### Keep fixtures

`adapter_fixture_keep` keeps a Site response with a saved Adapter: an entry of `indexer_response`, one written by hand, or another Adapter's fixture. `expect` says what it should yield: a `failure`, or `at_least` so many Listings. Without it, no error and no failure; from a Listing page, at most half its Listings dropped.

<!-- example: adapter_fixture_keep -->
```json
{
  "adapter": "example",
  "name": "feed",
  "expect": {"at_least": 2},
  "from": {"recent": {"indexer_id": "example", "index": 0}}
}
```

A cookie refuses the keep. So does a run of 16 or more letters and digits, unless it is a 40-digit hex info hash or the value of a parameter `plain_params` names. The refusal says where the run is, never what it is: replace it with `SCRUBBED`. `adapter_fixture_list` reads the fixtures back. Another Adapter takes one with `from.fixture`.

`adapter_check` with the Adapter's `id` runs every fixture; `fixtures_run` counts them. A problem at `fixture feed` says what it expected and what came back. With `adapter` as well, it checks an edit on the saved Adapter's fixtures.

<!-- example: adapter_check saved -->
```json
{"id": "example"}
```

### What a save checks

A save of an Adapter runs `adapter_check` on its fixtures.

- A header or source problem always refuses the save.
- A failing fixture refuses it while a Tracker that is on uses the Adapter. Otherwise the Adapter saves, and the answer lists its `problems`.
- Turning a Tracker on over an Adapter with a failing fixture is refused, on the Tracker's `adapter`. So is moving a Tracker that is on to it.

A refusal carries the same `problems`.

A save that adds a host answers `hosts_added`. A Tracker's key can be sent to those hosts, so Activity names them, with who saved.

A save by a Token that lets a saved Tracker reach a new host is refused, unless `secrets` gives that Tracker's Secrets again. That is so for a host added to its Adapter and for a move to another Adapter. A person can also make the save on the Adapter's page.

## 7. Watch the first Feed poll

The `new_releases` Schedule polls every Feed, and a saved Tracker's Feed at once. To poll again now:

<!-- example: schedule_run -->
```json
{"schedule_id": "new_releases"}
```

It answers as the poll starts. Once `schedule_list` shows the run ended, `feed_list` shows how it went. A first poll reads one page.

<!-- example: feed_list answer -->
```json
{"feeds": [{"indexer_id": "example", "error": null, "failing": null, "seen": 2, "dropped": {}}]}
```

If `failing` is set, `warning_list` has an `indexer_failing` Warning that says why. Read the answer with `indexer_response`, fix the Adapter, check it as in step 3, and save it again. A good poll or search clears it.

## What Bowerbird holds every Adapter to

These hold for every Adapter. The numbers are in the contract's `limits`.

| Limit | What happens |
|---|---|
| Hosts | A request or link reaches only the header's `hosts` and the host of the Tracker's `url`, over https on its usual port. Plain http or another port works only as that `url` has it. On the host of the `url`, a Secret goes only to the scheme and port of the `url`. It is never part of the host. A request follows no redirect: the 3xx reaches `parse`. |
| Secrets | The Adapter sees markers only, but for a user name the site's answer holds. `response.url` is the address as the Script wrote it. A Tracker names only Secrets under `tracker.<its id>.`. |
| Headers | A request sets no `host`, `content-length`, `transfer-encoding` or `connection`: Bowerbird does. A link fetch carries the sign-in's cookie, or else the `Cookie` header of `feed_request`. If the link has no marker, it also carries the headers of `feed_request` that have one. A redirect to another host gets none of them. |
| Rate limit | Every request, sign-in step and link fetch waits its turn. The Tracker's `rate_limit` wins, else the Adapter's, else `limits.rate_limit`. It is written `{calls: 10/m, at_once: 5, daily: 1000/d}`; the `daily` count resets at 00:00 UTC. |
| Proxy | A Tracker's `proxy`, `http://host:port`, carries every request, sign-in step and link fetch. The Adapter never sees it. A proxy that is down, or refuses an https host, reads as the site not answering, and costs no sign-in. |
| Pages | A Feed poll reads at most `limits.feed_pages`, a first poll one. A search reads the Tracker's `pages_per_search`. A live `indexer_test` of an unsaved Tracker reads one. |
| Sign-ins | At most `limits.sign_ins`, like `3/d`, counted by UTC day, besides the first after each start. A refused one is not tried again until a person acts (below). |
| Each call | Operations, time, string and response sizes are capped, and a returned value nests at most 128 levels. Past one, the call fails. `html` refuses a page of more than `limits.html_elements` elements, and a regex is at most `limits.regex_text` long. There is no `sleep` and no clock. |
| Cookies | A sign-in keeps at most 50, 8,000 bytes together. The `session_cookie` always has room. |
| Listings | A Listing that breaks the contract is dropped and counted. A page with more than half dropped fails. A `published_at` in the future becomes now, an `info_url` off the hosts is left out, and a `category` is cut to 200 characters. |
| Errors | The Script's own error, or a limit hit, makes the Tracker failing (`changed`), with a Warning. A message is cut to 300 characters. |

## A site with a sign-in form

The header gains `sign_in: [form]`, two secret `variables`, `username` and `password`, and `session_cookie`, the cookie that proves a sign-in worked. The Script gains `login`. It returns one request at a time, and `()` once signed in. Bowerbird sends each request and keeps the cookies. The Adapter sees only their markers.

<!-- example: login -->
```rhai
fn login(sign_in) {
    let response = sign_in.response;
    if response == () {
        return #{
            method: "POST",
            url: url(sign_in.url, "login"),
            form: #{ user: access("username"), pass: access("password") },
        };
    }
    if response.status == 302 {
        return ();
    }
    let page = response.html();
    if page.first("#captcha") != () {
        throw challenge("a CAPTCHA");
    }
    throw signed_out(page.text(".error") ?? "the form came back");
}
```

With `session_cookie: sid`, the `()` signs in only if the site set `sid`. Check it on recorded answers as in step 3, with `"function": "login"`. On a page with a CAPTCHA it yields `{"failure": "challenge"}`.

### When the site asks for a CAPTCHA or a second factor

Bowerbird never answers one.

1. `login` throws `challenge`. The sign-in stops there.
2. Bowerbird holds the sign-in. The hold is stored, so a restart keeps it. It sends no more sign-ins for this Tracker.
3. Its Feed polls and searches fail: `signed out: the site asks for a CAPTCHA`. The Tracker is failing, with an `indexer_failing` Warning. `tracker_list` shows the hold.
4. A person signs in to the site in a browser and, if the site allows it, turns off the CAPTCHA or second factor for the account.
5. They clear the hold: Clear hold on the Tracker's page in Settings > Trackers, or `sign_in_hold_clear`. Changing the Tracker's password clears it too.
6. The next poll or search signs in once.

A wrong password is held the same way, after one try. If the site asks for a CAPTCHA at every sign-in, a person can sign in with their own browser and give the Tracker the cookie: [A site where only a person can sign in](../ADD_TRACKER.md#a-site-where-only-a-person-can-sign-in).
