# Releases

Cryptdeck has no servers. Users get it from [GitHub Releases](https://github.com/m411s/Cryptdeck/releases).

## Before a release

Move the entries under **Unreleased** in the [changelog](../CHANGELOG.md) to the new version and add the date. The
workflows don't do this. Also update the places marked "not released yet" in the README, `PRIVACY.md` and the
[roadmap](roadmap.md). Merge both via a reviewed PR before you start the release.

## Publish a release

A release takes two steps: GitHub builds it as a draft, then you sign and publish it on your own computer. Users see
nothing until the second step.

### 1. Build the draft

**Recommended:** open **Actions → Prepare release PR →
Run workflow**, pick `patch` (0.1.0 → 0.1.1), `minor` (0.1.0 → 0.2.0) or
`major` (0.1.0 → 1.0.0), and choose **Run workflow**. It updates the version
in `Cargo.toml` and `Cargo.lock`, pushes a release branch and shows a comparison link in the run summary.
Open the PR from that link to start normal CI. Review the notes and merge after checks pass.
Auto release builds the draft from the merged commit.
The build never replaces an existing draft or release. To rebuild a version, delete its draft first.
Use stable versions only. An installed prerelease can't update itself yet.
Give every pull request a Conventional Commits title such as `fix: …`, `feat: …` or `docs: …`, with `!` before the colon for a breaking change. The SemVer check rejects other titles and suggests the version increment. It skips bot pull requests.

The preparation workflow also adds the release to the Flatpak metadata
(`packaging/flatpak/io.github.m411s.Cryptdeck.metainfo.xml`). When bumping
by hand, add a `<release>` entry there too; the release build warns if
it's missing.

**Automatic:** when a push to `main` changes the version in `Cargo.toml` to
one that hasn't been released, the draft is built by itself. Run `cargo build` after editing the version, so `Cargo.lock` is
updated too, and commit both.

**By hand:** run the **Release** workflow from the Actions tab and enter the
current version, or push a matching tag:

```bash
git tag -a v0.2.0 -m "Cryptdeck 0.2.0"
```

```bash
git push origin v0.2.0
```

### 2. Sign and publish

You need the signing key and a [GitHub CLI](https://cli.github.com) from version 2.49.

```bash
packaging/sign-release.sh 0.2.0 /path/to/cryptdeck-release
```

The script downloads the draft, compares the checksums and checks that the release workflow built every file. It then
shows the commits, asks for confirmation and your key's passphrase, signs `SHA256SUMS.txt` and publishes the release.
Use an up-to-date checkout of `main` that you trust.

Don't publish a draft on GitHub's website. Without a signature, Cryptdeck refuses the update, and published releases
can't be changed any more (immutable releases). If it happens, release a new version.

### Files

Each release has these files, a `SHA256SUMS.txt` and its signature `SHA256SUMS.txt.sig`:

| File | Notes |
| --- | --- |
| `Cryptdeck-<version>-x86_64.AppImage` | Linux, glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later) |
| `cryptdeck-<version>-linux-x86_64.tar.gz` | Linux, plain binary |
| `Cryptdeck-<version>-macos-universal.dmg` | macOS 11+, Apple Silicon and Intel, ad-hoc signed |
| `Cryptdeck-<version>-windows-x86_64.zip` | Windows 10+, unsigned |
| `Cryptdeck-<version>-x86_64.flatpak` | Linux, Flatpak (freedesktop 25.08 runtime) |

The version must match `Cargo.toml` and must not have been released before,
or the workflow stops before building. A version with a hyphen
(`0.2.0-beta.1`) becomes a pre-release. Running the workflow without
a version, or pushing changes to `packaging/`, `assets/` or the workflow
itself, runs the same builds without publishing and leaves the files as
workflow artifacts.

## Check a download

In the download folder, check the files against the release's checksums:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

Releases after 0.4.4 are signed. Get
[`release-signers`](https://raw.githubusercontent.com/m411s/Cryptdeck/main/packaging/release-signers), then check the
signature of the checksums:

```bash
ssh-keygen -Y verify -f release-signers -I release@cryptdeck -n cryptdeck-release \
  -s SHA256SUMS.txt.sig < SHA256SUMS.txt
```

They also have a signed build provenance. It shows that the release workflow in this repository built the
file. With the [GitHub CLI](https://cli.github.com):

```bash
gh attestation verify Cryptdeck-<version>-x86_64.AppImage --repo m411s/Cryptdeck \
  --signer-workflow m411s/Cryptdeck/.github/workflows/release.yml
```

The provenance doesn't protect against someone who can change the code or the workflow in this repository. The
signature does, because its key isn't on GitHub. Cryptdeck's own updater checks the signature.

## Signing keys

The updater trusts the two keys in `packaging/release-signers`: a main key and a spare one. They were made once with:

```bash
packaging/new-signing-keys.sh <folder for the main key> <folder for the spare key>
```

- Keep both private keys off GitHub, each with its own passphrase and a backup. Keep the spare key away from the
  computer you work on.
- **Main key lost:** sign with the spare key. Put a new spare key into `packaging/release-signers` in that release.
- **A key was stolen:** remove its line, add a new one and release with the other key. Copies that haven't updated yet
  still trust the stolen key.
- **Both keys lost:** installed copies can't update themselves any more. Users have to download the next version by
  hand.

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
