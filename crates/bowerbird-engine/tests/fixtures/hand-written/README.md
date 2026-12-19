# Hand-written Jellyfin answers

`jellyfin/` answers `watch_sync`'s calls in `tests/watched.rs`: `Users.json` for `GET /Users`, `Items/played-<user>-<StartIndex>.json` for a user's played films and episodes, `Items/shows-<user>.json` for `GET /Items` by `Ids`.

Not recorded: no Jellyfin runs where the tests are written. Written in the shape of Jellyfin 10.10's `UserDto` and `BaseItemDtoQueryResult` as [api.jellyfin.org](https://api.jellyfin.org) documents them (`GET /Users`, `GET /Items`; `BaseItemDto.ProviderIds`, `SeriesId`, `ParentIndexNumber`, `IndexNumber`, `UserData.Played`, `UserData.LastPlayedDate`). Names, ids and dates are invented. `Paper Moon Road` is marked played with no `LastPlayedDate`, as Jellyfin answers for an item marked played by hand.
