# The demo library

60 films and shows for demos, pictures and tests. The library is made up, and every poster is drawn for it.

It is in [`docs/demo/`](demo). A demo loads all of it at once, so it is not one crate's test fixture.

- `library.json` holds the Titles, with their genre, rating, seasons, file, Profile, Media path and state. It also holds the Media paths and the episode names.
- `posters/` holds a WebP picture for each Title, 800 x 1,200. `posters.json` says how each is drawn.

## Load it

Build the app, then load the library into a new folder:

```sh
pnpm -C ui install && pnpm -C ui build
cargo build
node docs/demo/load.mjs <new folder>
```

It prints the command that starts Bowerbird on that folder, and the sign-in. The media files are empty and take no space. The posters load from GitHub. No Tracker or download client is set up, and no metadata service is called.

A test reads `library.json` itself.

## Add a Title

1. Add new Titles after the first twenty, which every list shows first. Make up a name. Search [IMDb](https://www.imdb.com/find/) for it, and pick another if a film or show has it.
2. Add a line to `titles` in `library.json`. Copy one of the same kind. `state` is `available`, `wanted`, `downloading` or `unreleased`, and only an `available` Title has a file in the library.
3. Add a line with the same name to `posters.json`. `scene` is one of `SCENES` in `art.mjs`, and `colors` go from dark to light.
4. Run `node docs/demo/draw.mjs` on a Mac with Chrome. It draws the posters that are missing.

## Take the pictures

`node docs/previews/run.mjs` takes the pictures of the README and the site again, on this library. It needs Chrome and the build above. The web copies go to `docs/previews/pictures/`, and larger PNG files to `target/previews/`.

Every other page it knows is in `docs/previews/shots.mjs`: `node docs/previews/run.mjs --only wants`.
