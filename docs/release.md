# Release

## Cutting a release

`release.yml` runs `.github/release.sh`. It takes the newest commit on main whose image run passed and releases what is already built, under the version that build is stamped with. So release numbers can skip: `v0.4.3`, then `v0.4.15`.

- With no such commit since the last `v` tag, it does nothing.
- The release gets the tag `v<version>`, the titles of the pull requests merged since the last one, and `SHA256SUMS` beside a `bowerbird` binary and its `THIRD-PARTY-NOTICES` for linux amd64 and arm64, taken out of the image.
- The image gets the tags `<version>` and `latest`.
- A run by hand is a dry run unless `dry_run` is off. The relay has no releases.

## The version

A new minor or major edits `version` under `[workspace.package]` in `Cargo.toml` and commits the `Cargo.lock` lines cargo rewrites with it (`cargo update -w`). Every crate inherits that version, so without the lock lines every `cargo build --locked` in CI fails. Nothing else is edited, committed back or stored outside git.

| In `Cargo.toml` | Commit on main | Its build's version |
| --- | --- | --- |
| `0.1.0`, unchanged | any | `0.1.N`, N = commits after the one that last changed the value |
| changed to `0.2.0` | that commit | `0.2.0` |
| `0.2.0` | the next three | `0.2.1`, `0.2.2`, `0.2.3` |
| changed to `1.0.0` | that commit | `1.0.0` |

- The third number in `Cargo.toml` is always 0, and no crate sets its own version. `the_version_is_the_workspaces_x_y_0_and_stated_from_one_constant` refuses anything else.
- `.github/version.sh` counts. `image.yml` and `relay.yml` hand its answer to the compiler as `BOWERBIRD_VERSION`, and the image is labeled and tagged with it. A line rewritten with the same value resets nothing.
- A build that was not handed a version (a plain `cargo build`) reads `X.Y.0+unstamped`. A build of a commit off main reads `X.Y.0+branch`. Against a relay's `min_version`, both count as `X.Y.0`. The hosted relay's count of installs leaves both out.
- The relay's `/about` `version` is that of its last Relay build, so it lags main's count until the relay next changes.

## When the minor changes

- The minor changes when a real feature lands: something a person or an agent could not do with Bowerbird before. A feature built over several pull requests changes it in the one that makes it usable.
- It also changes when an install and the relay stop understanding each other, because the relay's minimum version needs that boundary.
- It does not change for a fix, a rule made more accurate, a page reworked, an existing feature extended, a new optional field or a new reason constant.
- A maintainer decides when the major changes.

The minor changes in the same pull request as the change that causes it, so `X.Y.0` is exactly the first build with it. A pull request that needs the change and lacks it is sent back in review.
