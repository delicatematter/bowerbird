<p align="center">
  <img src="ui/public/bowerbird-icon.svg" alt="Bowerbird logo" width="128" />
</p>

# Bowerbird

<img src="assets/brand/mascot.svg" alt="Bowerbird mascot, an origami bird" width="96" align="right" />

One static Rust binary that finds, fetches and files media.

Start with [AGENTS.md](AGENTS.md). The design is in [issue #1](https://github.com/delicatematter/bowerbird/issues/1).

How Bowerbird keeps a wrong file from replacing a right one: [docs/wrong-file.md](docs/wrong-file.md).

To release, edit `version` in `Cargo.toml` and commit the `Cargo.lock` lines cargo rewrites: [docs/release.md](docs/release.md).
