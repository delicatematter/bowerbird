# Release

How a Bowerbird version gets its number, and how a release is cut. Read it before you cut a release or change the version in `Cargo.toml`. A wrong edit there breaks every locked build, and a missed one leaves the relay unable to tell which installs understand it. The principles behind how Bowerbird is built are in [engineering-principles.md](engineering-principles.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/release-dark.svg">
  <img src="diagrams/release-light.svg" alt="Each commit on main adds one to the last number of the version. A release takes the newest commit whose image is built, skips the ones before it and leaves out a newer one whose image is not done. It publishes the tag, the files and the image tags, and builds nothing.">
</picture>

Nobody writes the full version anywhere. `Cargo.toml` holds `X.Y.0`, and CI counts the commits on main since that value last changed. A release only publishes a build that already exists, under the version it already has.

## Cutting a release

`release.yml` cuts a release each day at about 07:00 UTC. Its schedule says 23:43, because GitHub starts our daily schedules 5 to 8 hours late. You can also run it by hand: that is a dry run unless you turn `dry_run` off. `.github/release.sh` does the work:

1. It takes the image `main` names, the newest that passed its checks. If its commit is not newer than the last published release, it does nothing.
2. It takes the version that image is stamped with. So release numbers can skip: `v0.4.3`, then `v0.4.15`.
3. It checks GitHub's record that `image.yml` built that image from that commit on `main`.
4. It takes the `bowerbird` binary and its `THIRD-PARTY-NOTICES` out of the image, for linux amd64 and arm64. It packs each as an archive, a deb and an rpm. A second job signs them ([Packages](#packages)). No file has the version in its name, so `releases/latest/download/<name>` is always the newest.
5. It makes the release `v<version>`, with `SHA256SUMS` and the titles of the pull requests merged since the last one.
6. It gives that same image, by digest, its release tags.

If a run fails partway, the next one, daily or by hand, does all the steps again. It releases what `main` names by then, so a version can keep its tag and never get a release.

A dry run on `main` signs too, and publishes nothing. On another branch it stops before the signing.

The workflow pushes the tag with a deploy key, whose private half is the secret `RELEASE_TAG_KEY` of the `release` environment. Without that secret, publishing the release makes the tag.
To make or replace the key, an admin runs `deploy/linux/tagkey.sh`.

The relay has no releases.

## Packages

The deb and the rpm hold the binary, [the systemd unit](../deploy/linux/bowerbird.service) and the `bowerbird` user it runs as until a drop-in names another. `deploy/linux/nfpm.yaml` says what goes in them, and `.github/packages.sh` builds them.

- A first install starts nothing, because the unit needs the media folder first.
- An upgrade restarts Bowerbird if it runs.
- A removal stops it and leaves the data, the drop-in and the user.

`.github/sign-packages.sh` signs the rpm files, and writes and signs the lists that apt and dnf read to find new versions. It fails without the signing key.

| For | Its address | Holds |
| --- | --- | --- |
| apt | `https://github.com/delicatematter/bowerbird/releases/latest/download/` | `InRelease` and `Packages`, which name the deb files of the release's tag |
| dnf | `https://bowerbird.sh/rpm/` | `repodata`, which names the rpm files of the release's tag |
| both | `bowerbird.asc`, in the release | the public key |

apt gets everything from the release. dnf wants its list in a folder, which a release cannot have, so `pages.yml` puts it on the site. `release.sh` starts `pages.yml` after each release.

After a change to the install steps, the packages or the unit, run `deploy/linux/test-installs.sh local <folder>`. It runs the README's Linux steps in Docker, on each kind of system, with packages built from your tree. `latest` runs them against what is published.

## The signing key

`deploy/linux/bowerbird.asc` is the whole public key: a root key, which signs nothing but subkeys, and each subkey that has not expired. The root's private part is in 1Password alone, and its fingerprint is `03509942658A152152446CDD6FE828CAF7320FA5`. A subkey signs the packages and lasts 2 years. Its private part is in 1Password and in the secret `PACKAGE_SIGNING_KEY` of the `release` environment, which only `main` can use.

- `deploy/linux/initkey.sh` made the root key, once.
- `deploy/linux/rekey.sh` makes a subkey, once a year. Merge the `bowerbird.asc` it writes.

The packages hold `bowerbird.asc`, so an update brings a machine the next subkey. A release is signed with the oldest subkey that has 30 days left, so a new one signs only after machines have had it for 11 months. A machine that was not updated in that time needs the install steps again.

## Image tags

`ghcr.io/delicatematter/bowerbird` has these:

| Tag | Names | Moves | Kept |
| --- | --- | --- | --- |
| `latest` | the newest release | each release | always |
| `v0` | the newest release of a major version | each release of it | always |
| `v0.19` | the newest release of a minor version | each release of it | always |
| `v0.19.9` | one release | never | 90 days |
| `main` | the newest merge that passed its checks, to try before its release | each merge | always |

### How long an image stays

`prune-images.yml` deletes old images each day, scheduled half an hour after the release, and logs each one. A run by hand is a dry run, as above. The numbers are at the top of the workflow.

- **A patch release** goes 90 days after its build, unless `latest`, `v0`, `v0.19` or `main` still names it. Pulling it then fails with `manifest unknown`, by digest too. A container that already has the image keeps running. The GitHub release and its binaries stay.
- **An image `main` has left**, never released, goes 2 days after its build. A deploy that pins `main` by digest has that long to move on.
- **`bowerbird-ci` and `bowerbird-relay`**, both private, keep their 10 newest tagged images, the pinned CI image and the relay's `main`.

An image is three versions on GitHub: the index and one for each platform. They stay and go together. Its signatures are kept with the repository, not in the package.

The repository needs the Admin role on each package, under "Manage Actions access" in the package's settings. GitHub lets nobody delete a version downloaded more than 5,000 times.

## Verify an image

GitHub signs each image as image.yml builds it, with a record of the commit and the run. You need the `gh` command, signed in to GitHub:

```sh
gh attestation verify oci://ghcr.io/delicatematter/bowerbird:v0 \
  --repo delicatematter/bowerbird \
  --signer-workflow delicatematter/bowerbird/.github/workflows/image.yml
```

It fails if the image was not built here. For a release's binary, unpack the archive and give the path of `bowerbird` in place of `oci://…`.

GitHub also signs which files a release has. For a file you downloaded:

```sh
gh release verify-asset v0.19.9 bowerbird-linux-amd64.deb -R delicatematter/bowerbird
```

What the image contains is signed too, as a CycloneDX list:

```sh
gh attestation verify oci://ghcr.io/delicatematter/bowerbird:v0 \
  --repo delicatematter/bowerbird \
  --predicate-type https://cyclonedx.org/bom \
  --format json --jq '.[0].verificationResult.statement.predicate' > sbom.json
```

## The version

To start a new minor or major, edit `version` under `[workspace.package]` in `Cargo.toml`, and commit the `Cargo.lock` lines that `cargo update -w` changes. Every crate takes that version, so without the lock lines every `cargo build --locked` in CI fails. Nothing else is edited. After the first release of a new major, change the image tag, like `v0`, in the install steps of `README.md` and `site/index.html`, and on this page.

| In `Cargo.toml` | Commit on main | Its build's version |
| --- | --- | --- |
| `0.1.0`, unchanged | any | `0.1.N`, N = commits after the one that last changed the value |
| changed to `0.2.0` | that commit | `0.2.0` |
| `0.2.0` | the next three | `0.2.1`, `0.2.2`, `0.2.3` |
| changed to `1.0.0` | that commit | `1.0.0` |

- The third number in `Cargo.toml` is always 0, and no crate sets its own version. `the_version_is_the_workspaces_x_y_0_and_stated_from_one_constant` refuses anything else.
- `.github/version.sh` counts, and the image is labeled with its answer. How it gets into the binary is in [build.md](architecture/build.md#the-version-is-counted-by-ci-and-compiled-in). A line rewritten with the same value resets nothing.
- A plain `cargo build` reads `X.Y.0+unstamped`, and a build of a commit off main `X.Y.0+branch`. Against a relay's `min_version` both count as `X.Y.0`. The hosted relay's count of installs leaves both out.
- The relay's `/about` `version` is that of its last relay build, so it is behind main's count until the relay next changes.

## When the minor changes

Change the minor when:

- A real feature lands: something a person or an agent could not do with Bowerbird before. When it takes several pull requests, the one that makes it usable changes the minor.
- An install and the relay stop understanding each other. The relay's minimum version needs that line.

Do not change it for a fix, a more accurate rule, a reworked page, a wider existing feature, a new optional field or a new reason constant.

A maintainer decides when the major changes.

The version changes in the same pull request as its cause, so `X.Y.0` is exactly the first build with it. A reviewer sends back a pull request that needs the change and lacks it.
