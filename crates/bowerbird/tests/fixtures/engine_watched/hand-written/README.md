# Hand-written Jellyfin and Plex answers

`jellyfin/` answers `watch_sync`'s calls in `tests/watched.rs`: `Users.json` for `GET /Users`, `Items/played-<user>-<StartIndex>.json` for a user's films and episodes, `Items/shows-<user>.json` for `GET /Items` by `Ids`.

Not recorded: no Jellyfin runs where the tests are written. Written in the shape of Jellyfin 10.10's `UserDto` and `BaseItemDtoQueryResult` as [api.jellyfin.org](https://api.jellyfin.org) documents them (`GET /Users`, `GET /Items`; `BaseItemDto.ProviderIds`, `SeriesId`, `ParentIndexNumber`, `IndexNumber`, `UserData.Played`, `UserData.LastPlayedDate`). Names, ids and dates are invented. `Paper Moon Road` is marked played with no `LastPlayedDate`, as Jellyfin answers for an item marked played by hand. `Copper Fields` is listed and was never played.

`plex/` answers the same pass's calls to a Plex: `library/sections.json` for `GET /library/sections`, `library/sections/<key>/all-<X-Plex-Container-Start>.json` for a section's films (`type=1`) or episodes (`type=4`), `library/metadata/300.json` for the show those episodes belong to.

Not recorded: no Plex runs where the tests are written. Written in the shape of the `MediaContainer` answers Plex's server API documentation ([developer.plex.tv/pms](https://developer.plex.tv/pms/)) gives for those calls: `Directory` with `key` and `type` for the sections; `Metadata` with `ratingKey`, `Guid` (`includeGuids=1`), `viewCount`, `lastViewedAt` (Unix seconds), and for an episode `grandparentRatingKey`, `parentIndex` and `index`; `totalSize` and `offset` for a paged answer. An item never played has no `viewCount`. Names, ids and dates are invented.
