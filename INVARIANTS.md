# Invariants

What always holds in Bowerbird. A change that breaks one is wrong, whatever its reason: raise it with the operator instead.

1. **One Library.** Everything Bowerbird holds is one catalogue, for now. Slicing it (films, shows, stand-up) is left to Jellyfin or Plex. A person never chooses a library.
2. **Media is tagged automatically.** A classifier gives each film and show every Tag its data supports: the kind of media, its genres, its studio or network and more.
3. **Disk location is scriptable.** A script reads a Title's tags and picks its folder. A Title that no rule takes lands in the default path.
4. **Quality describes a file. A Profile describes the file to find.** A Profile is a named script that reads source, resolution, size and other facts. Bowerbird ships the usual ones.
5. **A Want has one Profile**, which judges every release for that Want. A file is replaced only by one the Profile ranks clearly higher.
6. **A Want is pending or complete.** Pending while anything it asked for is missing, complete once all of it is there. There is no pause.
7. **Media is in the Library, wanted, or absent.** Removing something from the Library marks it removed and hides it; its files are deleted only if settings permit. Cancelling a Want stops new downloads; what is already there stays.
8. **Releases are followed, not hunted.** Bowerbird tails each indexer's feed of new releases about once an hour, searches when something is added, and remembers where it left off. After a gap it works through everything missing, gradually. Nobody knows when a release will appear, so it keeps combing, slowly and patiently.
9. **Season packs first.** Single episodes only when no pack will do.
10. **Everything has an id** wherever possible, shaped `entity_<alnum>`, for example `want_h9F30sfGp2yTnMpq0`. Every distinct release has its own stable id, so Bowerbird knows what it has seen and what it has processed.
