use bowerbird_core::config_patch::{Changed, ConfigPatch};
use bowerbird_http::RateLimit;

/// How `adapters.yaml` changed since version 1, oldest first; the shipped files are in `adapters/`.
/// The steps are in docs/architecture/config.md.
pub const PATCHES: &[ConfigPatch] = &[
    ConfigPatch {
        note: "Torznab asks for a whole anime by its TVDB id",
        changed: &[Changed::Field {
            item: "torznab",
            field: "source",
            from: r##"|
  fn feed_request(feed) {
      ask(feed, #{ t: "search", cat: "2000,5000" }, ())
  }

  fn capabilities_request(feed) {
      ask(feed, #{ t: "caps" }, ())
  }

  fn search_request(query) {
      if query.kind == "film" { film(query) } else { show(query) }
  }

  fn film(query) {
      let by = query.variables.film_by;
      let params = #{ t: "movie", cat: "2000" };
      if by == "IMDb id" && query.ids.imdb_id != () {
          params.imdbid = query.ids.imdb_id;
          return ask(query, params, "imdbid=" + query.ids.imdb_id);
      }
      if by == "TMDB id" && query.ids.tmdb_id != () {
          params.tmdbid = query.ids.tmdb_id;
          return ask(query, params, "tmdbid=" + query.ids.tmdb_id);
      }
      // `t=search`: a server may take no `q` with `t=movie`.
      params.t = "search";
      params.q = if query.year == () { query.name } else { query.name + " " + query.year };
      ask(query, params, params.q)
  }

  fn show(query) {
      let params = #{ t: "tvsearch", cat: "5000" };
      let tag = episode_tag(query);
      if query.air_date != () || query.absolute != () || query.season == () {
          params.t = "search";
          params.q = if tag == () { query.name } else { query.name + " " + tag };
          return ask(query, params, params.q);
      }
      params.season = query.season;
      params.ep = query.number;
      if query.variables.show_by == "TVDB id" && query.ids.tvdb_id != () {
          params.tvdbid = query.ids.tvdb_id;
          return ask(query, params, "tvdbid=" + query.ids.tvdb_id + " " + tag);
      }
      params.q = query.name;
      ask(query, params, query.name + " " + tag)
  }

  fn ask(input, params, terms) {
      let offset = input.next ?? 0;
      if params.t != "caps" {
          params.extended = 1;
          params.limit = 100;
          params.offset = offset;
      }
      let headers = #{};
      let key = input.variables.api_key;
      let header = input.variables.key_header;
      if key != () {
          if header == () {
              params.apikey = key;
          } else if header.to_lower() == "authorization" {
              headers[header] = "Bearer " + key;
          } else {
              headers[header] = key;
          }
      }
      #{ url: url(input.url, input.variables.path, params), headers: headers, state: offset, terms: terms }
  }

  fn parse(response) {
      if response.status == 401 || response.status == 403 {
          throw signed_out("the key was refused");
      }
      if response.status != 200 {
          throw site_said("HTTP " + response.status);
      }
      response.body = as_html(response.body);
      let page = response.html();
      let error = page.first("error[code]");
      if error != () {
          let code = error.attr("code");
          let said = error.attr("description") ?? "error " + code;
          if regex_match(code, "^10\\d$") {
              throw signed_out(said);
          }
          throw site_said(said);
      }
      if page.first("caps") != () {
          return #{ listings: [], found: found(page) };
      }
      if page.first("channel") == () {
          throw changed("not a Torznab feed");
      }
      let listings = page.select("item").map(|item| listing(item));
      let read = listings.len();
      // The Feed is read newest first, and a server that mixes several sites may not sort.
      listings.sort(|a, b| if a.published_at > b.published_at { -1 } else if a.published_at < b.published_at { 1 } else { 0 });
      // A server that caps a page under the 100 asked for caps it at 50.
      #{ listings: listings, next: if read > 0 && read % 50 == 0 { response.state + read } }
  }

  fn found(caps) {
      let film = takes(caps, "movie-search");
      let show = takes(caps, "tv-search");
      #{
          film_by: if "imdbid" in film { "IMDb id" } else if "tmdbid" in film { "TMDB id" } else { "Name" },
          show_by: if "tvdbid" in show { "TVDB id" } else { "Name" },
      }
  }

  // The parameters a search takes, none where the server has no such search.
  fn takes(caps, search) {
      let search = caps.first(search);
      if search == () || (search.attr("available") ?? "").to_lower() != "yes" {
          return [];
      }
      (search.attr("supportedparams") ?? "").to_lower().split(",").map(|param| { param.trim(); param })
  }

  // The feed as HTML that reads the same: CDATA as escaped text, no colon in a name, no
  // `<link>`, which holds no text in HTML, and an end tag for each `/>`.
  fn as_html(xml) {
      let html = "";
      for (part, at) in xml.split("<![CDATA[") {
          if at == 0 {
              html += part;
              continue;
          }
          let end = part.index_of("]]>");
          if end < 0 {
              throw changed("a CDATA section with no end");
          }
          let text = part.sub_string(0, end);
          text.replace("&", "&amp;");
          text.replace("<", "&lt;");
          html += text + part.sub_string(end + 3);
      }
      html.replace("torznab:attr", "extra");
      html.replace("newznab:attr", "extra");
      html.replace("<link>", "<page>");
      html.replace("</link>", "</page>");
      html.replace("/>", "></extra>");
      html
  }

  fn listing(item) {
      let extras = #{};
      for extra in item.select("extra[name]") {
          let name = extra.attr("name").to_lower();
          let value = extra.attr("value") ?? "";
          // The first of a repeated one, such as `category`.
          if value != "" && name !in extras {
              extras[name] = value;
          }
      }
      let seeders = number(extras.seeders);
      let peers = number(extras.peers);
      let leechers = number(extras.leechers);
      // `peers` counts both.
      if leechers == () && seeders != () && peers != () && peers >= seeders {
          leechers = peers - seeders;
      }
      let hash = extras.infohash ?? "";
      #{
          name: item.text("title"),
          link: item.attr("enclosure", "url") ?? extras.magneturl ?? item.text("page"),
          site_id: item.text("guid"),
          bytes: number(extras.size ?? item.text("size") ?? item.attr("enclosure", "length")),
          seeders: seeders,
          leechers: leechers,
          published_at: when(item.text("pubdate")),
          info_hash: if regex_match(hash, "^[0-9a-fA-F]{40}$") { hash },
          category: extras.category ?? item.text("category"),
          ids: #{
              imdb_id: imdb(extras.imdbid ?? extras.imdb),
              tmdb_id: number(extras.tmdbid),
              tvdb_id: number(extras.tvdbid),
          },
      }
  }

  fn imdb(id) {
      if id == () || id.starts_with("tt") { id } else { "tt" + id }
  }

  fn when(text) {
      if text == () {
          return ();
      }
      text.replace("GMT", "+0000");
      text.replace("UTC", "+0000");
      date(text, "%a, %d %b %Y %H:%M:%S %z")
  }
"##,
            to: r##"|
  fn feed_request(feed) {
      ask(feed, #{ t: "search", cat: "2000,5000" }, ())
  }

  fn capabilities_request(feed) {
      ask(feed, #{ t: "caps" }, ())
  }

  fn search_request(query) {
      if query.kind == "film" { film(query) } else { show(query) }
  }

  fn film(query) {
      let by = query.variables.film_by;
      let params = #{ t: "movie", cat: "2000" };
      if by == "IMDb id" && query.ids.imdb_id != () {
          params.imdbid = query.ids.imdb_id;
          return ask(query, params, "imdbid=" + query.ids.imdb_id);
      }
      if by == "TMDB id" && query.ids.tmdb_id != () {
          params.tmdbid = query.ids.tmdb_id;
          return ask(query, params, "tmdbid=" + query.ids.tmdb_id);
      }
      // `t=search`: a server may take no `q` with `t=movie`.
      params.t = "search";
      params.q = if query.year == () { query.name } else { query.name + " " + query.year };
      ask(query, params, params.q)
  }

  fn show(query) {
      let params = #{ t: "tvsearch", cat: "5000" };
      let tag = episode_tag(query);
      let numbered = query.air_date == () && query.absolute == ();
      if numbered && query.variables.show_by == "TVDB id" && query.ids.tvdb_id != () {
          params.tvdbid = query.ids.tvdb_id;
          params.season = query.season;
          params.ep = query.number;
          let terms = "tvdbid=" + query.ids.tvdb_id;
          return ask(query, params, if tag == () { terms } else { terms + " " + tag });
      }
      let words = if tag == () { query.name } else { query.name + " " + tag };
      if numbered && query.season != () {
          params.season = query.season;
          params.ep = query.number;
          params.q = query.name;
      } else {
          params.t = "search";
          params.q = words;
      }
      ask(query, params, words)
  }

  fn ask(input, params, terms) {
      let offset = input.next ?? 0;
      if params.t != "caps" {
          params.extended = 1;
          params.limit = 100;
          params.offset = offset;
      }
      let headers = #{};
      let key = input.variables.api_key;
      let header = input.variables.key_header;
      if key != () {
          if header == () {
              params.apikey = key;
          } else if header.to_lower() == "authorization" {
              headers[header] = "Bearer " + key;
          } else {
              headers[header] = key;
          }
      }
      #{ url: url(input.url, input.variables.path, params), headers: headers, state: offset, terms: terms }
  }

  fn parse(response) {
      if response.status == 401 || response.status == 403 {
          throw signed_out("the key was refused");
      }
      if response.status != 200 {
          throw site_said("HTTP " + response.status);
      }
      response.body = as_html(response.body);
      let page = response.html();
      let error = page.first("error[code]");
      if error != () {
          let code = error.attr("code");
          let said = error.attr("description") ?? "error " + code;
          if regex_match(code, "^10\\d$") {
              throw signed_out(said);
          }
          throw site_said(said);
      }
      if page.first("caps") != () {
          return #{ listings: [], found: found(page) };
      }
      if page.first("channel") == () {
          throw changed("not a Torznab feed");
      }
      let listings = page.select("item").map(|item| listing(item));
      let read = listings.len();
      // The Feed is read newest first, and a server that mixes several sites may not sort.
      listings.sort(|a, b| if a.published_at > b.published_at { -1 } else if a.published_at < b.published_at { 1 } else { 0 });
      // A server that caps a page under the 100 asked for caps it at 50.
      #{ listings: listings, next: if read > 0 && read % 50 == 0 { response.state + read } }
  }

  fn found(caps) {
      let film = takes(caps, "movie-search");
      let show = takes(caps, "tv-search");
      #{
          film_by: if "imdbid" in film { "IMDb id" } else if "tmdbid" in film { "TMDB id" } else { "Name" },
          show_by: if "tvdbid" in show { "TVDB id" } else { "Name" },
      }
  }

  // The parameters a search takes, none where the server has no such search.
  fn takes(caps, search) {
      let search = caps.first(search);
      if search == () || (search.attr("available") ?? "").to_lower() != "yes" {
          return [];
      }
      (search.attr("supportedparams") ?? "").to_lower().split(",").map(|param| { param.trim(); param })
  }

  // The feed as HTML that reads the same: CDATA as escaped text, no colon in a name, no
  // `<link>`, which holds no text in HTML, and an end tag for each `/>`.
  fn as_html(xml) {
      let html = "";
      for (part, at) in xml.split("<![CDATA[") {
          if at == 0 {
              html += part;
              continue;
          }
          let end = part.index_of("]]>");
          if end < 0 {
              throw changed("a CDATA section with no end");
          }
          let text = part.sub_string(0, end);
          text.replace("&", "&amp;");
          text.replace("<", "&lt;");
          html += text + part.sub_string(end + 3);
      }
      html.replace("torznab:attr", "extra");
      html.replace("newznab:attr", "extra");
      html.replace("<link>", "<page>");
      html.replace("</link>", "</page>");
      html.replace("/>", "></extra>");
      html
  }

  fn listing(item) {
      let extras = #{};
      for extra in item.select("extra[name]") {
          let name = extra.attr("name").to_lower();
          let value = extra.attr("value") ?? "";
          // The first of a repeated one, such as `category`.
          if value != "" && name !in extras {
              extras[name] = value;
          }
      }
      let seeders = number(extras.seeders);
      let peers = number(extras.peers);
      let leechers = number(extras.leechers);
      // `peers` counts both.
      if leechers == () && seeders != () && peers != () && peers >= seeders {
          leechers = peers - seeders;
      }
      let hash = extras.infohash ?? "";
      #{
          name: item.text("title"),
          link: item.attr("enclosure", "url") ?? extras.magneturl ?? item.text("page"),
          site_id: item.text("guid"),
          bytes: number(extras.size ?? item.text("size") ?? item.attr("enclosure", "length")),
          seeders: seeders,
          leechers: leechers,
          published_at: when(item.text("pubdate")),
          info_hash: if regex_match(hash, "^[0-9a-fA-F]{40}$") { hash },
          category: extras.category ?? item.text("category"),
          ids: #{
              imdb_id: imdb(extras.imdbid ?? extras.imdb),
              tmdb_id: number(extras.tmdbid),
              tvdb_id: number(extras.tvdbid),
          },
      }
  }

  fn imdb(id) {
      if id == () || id.starts_with("tt") { id } else { "tt" + id }
  }

  fn when(text) {
      if text == () {
          return ();
      }
      text.replace("GMT", "+0000");
      text.replace("UTC", "+0000");
      date(text, "%a, %d %b %Y %H:%M:%S %z")
  }
"##,
        }],
        migrate: None,
    },
    ConfigPatch {
        note: "A rate limit counts calls per minute or per hour, and has no daily limit",
        changed: &[],
        migrate: Some(RateLimit::migrate),
    },
];
