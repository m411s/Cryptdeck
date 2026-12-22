# Releases

Cryptdeck has no servers. Users get it from [GitHub Releases](https://github.com/m411s/Cryptdeck/releases).

## Before a release

Move the entries under **Unreleased** in the [changelog](../CHANGELOG.md) to the new version and add the date. The
workflows don't do this. Also update the places marked "not released yet" in the README, `PRIVACY.md` and the
[roadmap](roadmap.md). Push both to `main` before you start the release.

## Publish a release

**One click (recommended):** open **Actions → Bump version and release →
Run workflow**, pick `patch` (0.1.0 → 0.1.1), `minor` (0.1.0 → 0.2.0) or
`major` (0.1.0 → 1.0.0), and choose **Run workflow**. It updates the version
in `Cargo.toml` and `Cargo.lock`, commits that to `main`, then builds and
publishes the release.

The one-click workflow also adds the release to the Flatpak metadata
(`packaging/flatpak/io.github.m411s.Cryptdeck.metainfo.xml`). When bumping
by hand, add a `<release>` entry there too; the release build warns if
it's missing.

**Automatic:** when a push to `main` changes the version in `Cargo.toml` to
one that hasn't been released, the release is built and published by
itself. Run `cargo build` after editing the version, so `Cargo.lock` is
updated too, and commit both.

**By hand:** run the **Release** workflow from the Actions tab and enter the
current version, or push a matching tag:

```bash
git tag -a v0.2.0 -m "Cryptdeck 0.2.0"
```

```bash
git push origin v0.2.0
```

Each release has these files and a `SHA256SUMS.txt`:

| File | Notes |
| --- | --- |
| `Cryptdeck-<version>-x86_64.AppImage` | Linux, glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later) |
| `cryptdeck-<version>-linux-x86_64.tar.gz` | Linux, plain binary |
| `Cryptdeck-<version>-macos-universal.dmg` | macOS 11+, Apple Silicon and Intel, ad-hoc signed |
| `Cryptdeck-<version>-windows-x86_64.zip` | Windows 10+, unsigned |
| `Cryptdeck-<version>-x86_64.flatpak` | Linux, Flatpak (freedesktop 25.08 runtime) |

The version must match `Cargo.toml` and must not have been released before,
or the workflow stops before building. A version with a hyphen
(`0.2.0-beta.1`) is published as a pre-release. Running the workflow without
a version, or pushing changes to `packaging/`, `assets/` or the workflow
itself, runs the same builds without publishing and leaves the files as
workflow artifacts.

## Check a download

In the download folder, check the files against the release's checksums:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

Releases after 0.4.4 have a signed build provenance. It shows that the release workflow in this repository built the
file. With the [GitHub CLI](https://cli.github.com):

```bash
gh attestation verify Cryptdeck-<version>-x86_64.AppImage --repo m411s/Cryptdeck \
  --signer-workflow m411s/Cryptdeck/.github/workflows/release.yml
```

This doesn't protect against someone who can change the code or the workflow in this repository. Cryptdeck's own updater
doesn't check the provenance yet, only `SHA256SUMS.txt`.

## Flatpak

To build it yourself: `packaging/flatpak/build.sh` (add `--bundle` for a
`.flatpak` file).

### Flathub

To publish on Flathub, fork
[flathub/flathub](https://github.com/flathub/flathub), add the manifest
from `packaging/flatpak/` with a `git` source pointing at a release tag
instead of `type: dir`, plus the generated `cargo-sources.json`, and open
a pull request. Flathub's reviewers check the permissions in the manifest;
each one has a comment explaining why it's needed.

## Licence notices

`THIRD-PARTY-LICENSES.html` is generated from `Cargo.lock` with
[cargo-about](https://embarkstudios.github.io/cargo-about/):

```bash
cargo install --locked cargo-about --features cli
cargo about generate --locked --fail packaging/about.hbs -o THIRD-PARTY-LICENSES.html
```
