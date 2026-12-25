# Release

How a Bowerbird version gets its number, and how a release is cut. Read it before you cut a release or change the version in `Cargo.toml`. A wrong edit there breaks every locked build, and a missed one leaves the relay unable to tell which installs understand it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/release-dark.svg">
  <img src="diagrams/release-light.svg" alt="Each commit on main adds one to the last number of the version. A release takes the newest commit whose image is built, skips the ones before it and leaves out a newer one whose image is not done. It publishes the tag, the files and the image tags, and builds nothing.">
</picture>

Nobody writes the full version anywhere. `Cargo.toml` holds `X.Y.0`, and CI counts the commits on main since that value last changed. A release only publishes a build that already exists, under the version it already has.

## Cutting a release

`release.yml` cuts a release each day at about 07:00 UTC. Its schedule says 23:43, because GitHub starts our daily schedules 5 to 8 hours late. You can also run it by hand: that is a dry run unless you turn `dry_run` off. `.github/release.sh` does the work:

1. It takes the image `main` names, the newest that passed its checks. If its commit is not newer than the last `v` tag, it does nothing.
2. It takes the version that image is stamped with. So release numbers can skip: `v0.4.3`, then `v0.4.15`.
3. It takes the `bowerbird` binary and its `THIRD-PARTY-NOTICES` out of the image, for linux amd64 and arm64, and writes `SHA256SUMS`.
4. It makes the release `v<version>`, with the titles of the pull requests merged since the last one.
5. It gives that same image, by digest, its release tags.

The workflow pushes the tag with a deploy key, whose private half is the secret `RELEASE_TAG_KEY` of the `release` environment. Without that secret, publishing the release makes the tag.
To make or replace the key, an admin runs `deploy/linux/tagkey.sh`.

The relay has no releases.

## Image tags

`ghcr.io/delicatematter/bowerbird` has these:

| Tag | Names | Moves | Kept |
| --- | --- | --- | --- |
| `latest` | the newest release | each release | always |
| `v0` | the newest release of a major version | each release of it | always |
| `v0.6` | the newest release of a minor version | each release of it | always |
| `v0.6.0` | one release | never | 90 days |
| `main` | the newest merge that passed its checks, to try before its release | each merge | always |

- Someone who does not use `latest` should stay on `v0` or `v0.6`.

### How long an image stays

`prune-images.yml` deletes old images each day, scheduled half an hour after the release. You can also run it by hand: that is a dry run unless you turn `dry_run` off. It logs each one. The numbers are at the top of the workflow.

- **A patch release** goes 90 days after its build, unless `latest`, `v0`, `v0.6` or `main` still names it. Pulling it then fails with `manifest unknown`, by digest too. A container that already has the image keeps running. The GitHub release and its binaries stay.
- **An image `main` has left**, never released, goes 2 days after its build. A deploy that pins `main` by digest has that long to move on.
- **`bowerbird-ci` and `bowerbird-relay`**, both private, keep their 10 newest tagged images, the pinned CI image and the relay's `main`.

An image is three versions on GitHub: the index and one for each platform. They stay and go together. Its signatures are kept with the repository, not in the package.

The repository needs the Admin role on each package, under "Manage Actions access" in the package's settings. GitHub lets nobody delete a version downloaded more than 5,000 times.

## Verify an image

GitHub signs each image as image.yml builds it, with a record of the commit and the run. You need the `gh` command, signed in to GitHub:

```sh
gh attestation verify oci://ghcr.io/delicatematter/bowerbird:latest \
  --repo delicatematter/bowerbird \
  --signer-workflow delicatematter/bowerbird/.github/workflows/image.yml
```

It fails if the image was not built here. For a release's binary, unpack the archive and give the path of `bowerbird` in place of `oci://…`.

What the image contains is signed too, as a CycloneDX list:

```sh
gh attestation verify oci://ghcr.io/delicatematter/bowerbird:latest \
  --repo delicatematter/bowerbird \
  --predicate-type https://cyclonedx.org/bom \
  --format json --jq '.[0].verificationResult.statement.predicate' > sbom.json
```

## The version

To start a new minor or major, edit `version` under `[workspace.package]` in `Cargo.toml`, and commit the `Cargo.lock` lines that `cargo update -w` changes. Every crate takes that version, so without the lock lines every `cargo build --locked` in CI fails. Nothing else is edited.

| In `Cargo.toml` | Commit on main | Its build's version |
| --- | --- | --- |
| `0.1.0`, unchanged | any | `0.1.N`, N = commits after the one that last changed the value |
| changed to `0.2.0` | that commit | `0.2.0` |
| `0.2.0` | the next three | `0.2.1`, `0.2.2`, `0.2.3` |
| changed to `1.0.0` | that commit | `1.0.0` |

- The third number in `Cargo.toml` is always 0, and no crate sets its own version. `the_version_is_the_workspaces_x_y_0_and_stated_from_one_constant` refuses anything else.
- `.github/version.sh` counts. `image.yml` and `relay.yml` give its answer to the compiler as `BOWERBIRD_VERSION`, and the image is labeled with it. A line rewritten with the same value resets nothing.
- A plain `cargo build` reads `X.Y.0+unstamped`, and a build of a commit off main `X.Y.0+branch`. Against a relay's `min_version` both count as `X.Y.0`. The hosted relay's count of installs leaves both out.
- The relay's `/about` `version` is that of its last Relay build, so it is behind main's count until the relay next changes.

## When the minor changes

Change the minor when:

- A real feature lands: something a person or an agent could not do with Bowerbird before. When it takes several pull requests, the one that makes it usable changes the minor.
- An install and the relay stop understanding each other. The relay's minimum version needs that line.

Do not change it for a fix, a more accurate rule, a reworked page, a wider existing feature, a new optional field or a new reason constant.

A maintainer decides when the major changes.

The version changes in the same pull request as its cause, so `X.Y.0` is exactly the first build with it. A reviewer sends back a pull request that needs the change and lacks it.
