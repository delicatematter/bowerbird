# A relay's answers

`about.json` is written by hand. It is what bowerbird-relay's `GET /about` answers with its sample config (`relay.example.toml` in delicatematter/bowerbird-relay): one entry per upstream, sorted by name. Every other answer a test relay gives is passed through from the TMDB and TheTVDB fixtures, as the relay passes upstream answers through.

`about_own.json` is written by hand too. It is what bowerbird-relay#25 serves: each upstream's pass-through paths, its own paths after them, and `serves`. The answers at its own paths are built in `src/relay_format.rs` from the TMDB and TheTVDB fixtures, as the relay builds them.
