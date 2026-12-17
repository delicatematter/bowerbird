# Hand-written Jellyfin and Emby answers

`<server>/System/Info.json` answers `GET /System/Info` with a key, for `jellyfin_test`. Written by hand in the shape of Jellyfin 10.10's `SystemInfo` and Emby 4.8's; names, addresses and ids are invented.

Not recorded: no Jellyfin runs where the tests are written. The one field read is `ProductName`: Jellyfin answers `Jellyfin Server`, its assembly's product name ([`PublicSystemInfo.ProductName`](https://github.com/jellyfin/jellyfin/blob/master/MediaBrowser.Model/System/PublicSystemInfo.cs), filled from [`ApplicationProductName`](https://github.com/jellyfin/jellyfin/blob/master/Emby.Server.Implementations/ApplicationHost.cs)), and Emby, which shares the API, `Emby Server`.
