// The Lamp Room, a made-up lending library of reels: `/door` lets a member in, `/lobby` greets
// them, and `/shelf` lists the reels.
fn login(sign_in) {
    let seen = sign_in.response;
    if seen == () {
        let slip = #{ member: access("username"), phrase: access("password"), stay: "yes" };
        return #{ method: "POST", url: url(sign_in.url, "door"), form: slip, state: "knocked" };
    }
    if seen.state != "knocked" {
        if greeted(seen) {
            return ();
        }
        throw signed_out("the lobby greets nobody");
    }
    // The door answers 200 only to turn somebody away.
    if seen.status == 200 {
        throw signed_out(seen.html().text("p.door-note") ?? "the door stayed shut");
    }
    if seen.status < 300 || seen.status >= 400 {
        throw site_said("the door answered HTTP " + seen.status);
    }
    #{ url: url(sign_in.url, "lobby"), state: "looking" }
}

fn greeted(page) {
    page.status == 200 && page.html().first("nav .member-name") != ()
}

fn feed_request(feed) {
    shelf(feed.url, feed.categories, #{ sort: "newest" }, feed.next)
}

fn search_request(query) {
    let ask = #{ sort: "title" };
    if query.kind == "film" && query.ids.imdb_id != () {
        ask.imdb = query.ids.imdb_id;
    } else {
        ask.title = query.name;
        let tag = episode_tag(query);
        if tag != () {
            ask.title += " " + tag;
        }
    }
    shelf(query.url, query.categories, ask, query.next)
}

// `room` is sent once for each category, and a map holds a key once.
fn shelf(base, rooms, ask, after) {
    if after != () {
        ask.after = after;
    }
    #{ url: url(base, rooms.reduce(|path, room| path + "room=" + room + "&", "shelf?"), ask) }
}

fn parse(response) {
    let status = response.status;
    if status >= 300 && status < 400 {
        throw signed_out("sent away to " + (response.headers.location ?? "no address"));
    }
    if status != 200 {
        throw site_said("the shelf answered HTTP " + status);
    }
    if !greeted(response) {
        throw signed_out("the shelf greets nobody");
    }
    let page = response.html();
    let site = response.url.split("shelf")[0];
    let listings = [];
    for reel in page.select("table.shelf tr.reel") {
        let card = reel.attr("td.title a", "href") ?? "";
        let reel_number = regex_captures(card, "reel/(\\d+)$");
        if reel_number == () {
            continue;
        }
        // The day and the hour are two cells.
        let shelved = (reel.text("td.day") ?? "") + " " + (reel.text("td.hour") ?? "");
        shelved.replace(" h", "");
        listings.push(#{
            name: reel.text("td.title a"),
            link: url(site, "take", #{ reel: reel_number[1], key: access("key") }),
            info_url: url(site, card),
            site_id: reel_number[1],
            bytes: size(reel.text("td.weight") ?? ""),
            seeders: parse_int(reel.text("td.lending") ?? ""),
            leechers: number(reel.text("td.waiting")),
            published_at: date(shelved, "%d.%m.%Y %H:%M", "Europe/Lisbon"),
            ids: #{ imdb_id: reel.attr("td.title", "data-imdb") },
        });
    }
    let older = regex_captures(page.attr("a.older", "href") ?? "", "after=(\\d+)");
    #{ listings: listings, next: if older == () { () } else { parse_int(older[1]) } }
}
