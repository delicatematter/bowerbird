# Invariants

What always holds in Bowerbird. A change that breaks one is wrong, whatever its reason: raise it with the operator instead.

1. **One Library.** Everything Bowerbird holds is one catalogue, for now. Slicing it (films, shows, stand-up) is left to Jellyfin or Plex. A person never chooses a library.
2. **Media is tagged automatically.** A classifier gives each film and show every Tag its data supports: the kind of media, its genres, its studio or network and more.
3. **Disk location is scriptable.** A script reads a Title's tags and picks its folder. A Title that no rule takes lands in the default path.
4. **Quality describes a file. A Profile describes the file to find.** A Profile is a named script that reads source, resolution, size and other facts. Bowerbird ships the usual ones.
5. **A Want has one Profile**, which judges every release for that Want. It stays with the media afterwards. A file is replaced only by one the Profile ranks clearly higher.
6. **A Want is a pending request.** It exists while anything it asked for is missing and goes away once all of it is there. Wants are the queue of what is pending or in progress, not a second copy of the Library. There is no pause.
7. **Media is in the Library, wanted, or absent.** Removing something from the Library marks it removed and hides it; its files are deleted only if settings permit. Cancelling a Want stops new downloads; what is already there stays.
8. **Releases are followed, not hunted.** Bowerbird follows each indexer's feed of new releases where one exists, and remembers where it left off. Where there is no feed it searches instead, infrequently, about daily. It searches when something is added, and after a gap it works through everything missing, gradually. Nobody knows when a release will appear, so it keeps combing, slowly and patiently.
9. **Season packs first.** Single episodes only when no pack will do.
10. **Everything has an id** wherever possible, shaped `entity_<alnum>`, for example `want_h9F30sfGp2yTnMpq0`. Every distinct release has its own stable id, so Bowerbird knows what it has seen and what it has processed.
11. **Files are never lost.** Bowerbird changes or deletes a file in the Library only when a better one replaces it, and only after the new file is in place. A failed upgrade never costs the file already there.
12. **Nothing enters the Library unchecked.** Archives are unpacked and videos are checked first; samples and unreadable files are refused.
13. **Bowerbird works with the library a person already has.** It scans it, takes in new files that appear (this can be switched off), and never renames what is already there. What it creates itself follows one pattern, `Title (Year)`, always with the year.
14. **A file that disappears is a warning, not a download.** People delete things from disk on purpose. Bowerbird says so and the person decides; something removed is not taken in again by a scan.
15. **Bowerbird is a polite client.** Every call to an indexer passes a rate limit, and a service that is down is retried later, never hammered.
16. **A request stays alive.** One that finds nothing keeps being looked for. Once its film or episode has been out for six months (a setting), Bowerbird asks whether it is still wanted.
17. **Nobody is anonymous.** Everyone signs in, with a password or through OIDC, and both can be on at once. Users are emails. There are no roles.
18. **The UI is live.** A page shows a change when it happens, with no reload.
19. **Config changes go through the API,** which writes the files. Agents do not touch the filesystem.
