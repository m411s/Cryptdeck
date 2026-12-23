# Cryptdeck

A cross-platform desktop GUI for VeraCrypt volumes, written in Rust with
[iced](https://iced.rs).

![Cryptdeck with one volume unlocked](docs/screenshot.png)

> [!WARNING]
> **Early prototype, use at your own risk.** Linux works (through udisks2,
> or the VeraCrypt CLI). Windows support is new and still being tested, and
> macOS builds run but can't unlock volumes yet.
>
> Cryptdeck is provided "as is", without warranty of any kind, and its
> authors accept **no responsibility for any data loss** or other damage
> (see [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE)).
> Keep backups of anything you can't afford to lose: copies of your files,
> and VeraCrypt's backup of each volume's header (VeraCrypt: **Tools →
> Backup Volume Header**). Nobody can recover a volume whose password
> you've forgotten. Cryptdeck is an independent project, not made, endorsed
> or supported by IDRIX or the VeraCrypt project.

## Quick start

1. On Linux, Cryptdeck uses your system's disk service (udisks2), so you
   don't need VeraCrypt. Many distributions (Ubuntu, Debian, Fedora) ship
   udisks2 with VeraCrypt detection switched off; if so, Cryptdeck shows a
   **Turn on VeraCrypt support** button that fixes it once, with one
   administrator password (see [udisks2 setup](#udisks2-setup-linux)).
   Elsewhere, or if udisks2 isn't available, install
   [VeraCrypt](https://www.veracrypt.fr/en/Downloads.html).
2. Download Cryptdeck from the
   [Releases page](https://github.com/m411s/Cryptdeck/releases). On Linux,
   take the AppImage, make it executable (`chmod +x Cryptdeck-*.AppImage`)
   and run it.
   Or install the `.deb` (`sudo apt install ./cryptdeck_*_amd64.deb`), or the Flatpak from the same page (see [Flatpak](#flatpak) below).
3. Choose **Add volume…**, or drag a volume file onto the window.
4. Enter the password and choose **Unlock**. If you set a PIM or keyfiles
   when creating the volume, add them under **Advanced options**.
5. Choose **Open** to see the files, and **Lock** when you're done.

Cryptdeck remembers the volumes you add (just their location, never
passwords), so next time you only need to choose **Unlock**. Unlocked
volumes stay unlocked until you lock them, even after you close Cryptdeck.

### Flatpak

Each release includes `Cryptdeck-<version>-x86_64.flatpak`. Install it with:

```bash
flatpak install --user ./Cryptdeck-*-x86_64.flatpak
```

It uses your system's udisks2 (there's no VeraCrypt fallback inside the
Flatpak sandbox) and can read volume files in your home folder and on
removable drives under `/media` and `/run/media`. Unlocking whole
partitions or drives (`/dev/…`) isn't available in the Flatpak.

To limit it to one folder in your home folder, for example `~/Volumes`, run
this and restart Cryptdeck. Keep your volumes and keyfiles in that folder:

```bash
flatpak override --user --nofilesystem=home --filesystem=~/Volumes io.github.m411s.Cryptdeck
```

`flatpak override --user --reset io.github.m411s.Cryptdeck` undoes it.

### udisks2 setup (Linux)

A VeraCrypt volume has no visible header: without the password it looks
like random data. udisks2 only checks unrecognised devices for VeraCrypt
when the file `/etc/udisks2/tcrypt.conf` exists (it can be empty), and
reads it when the service starts. **Turn on VeraCrypt support** creates
that file and restarts udisks2 through your desktop's password dialog
(polkit). To do it by hand:

```bash
sudo touch /etc/udisks2/tcrypt.conf
sudo systemctl restart udisks2
```

Restarting udisks2 doesn't unmount anything. The Flatpak can't make this
change from inside its sandbox, so there you'll need the commands above.

## Usage

See the [user guide](docs/usage.md) for languages, automatic locking, the system tray, updates and settings.

### Privacy

Cryptdeck collects nothing and has no servers: no telemetry, analytics,
crash reports or accounts. The only connection it makes on its own is the
update check, which asks GitHub for the latest release (you can turn it off
in Settings). It remembers only where your volumes are and your settings, on
your computer. See [PRIVACY.md](PRIVACY.md).

## How it works

Cryptdeck doesn't implement any cryptography. It drives udisks2 or VeraCrypt as a separate process. See
[Architecture](docs/architecture.md) for the backends and their status on each platform.

## Development

You need Rust 1.85 or newer.

```bash
cargo build --release
```

On Linux you need VeraCrypt (the console or GUI build) and polkit (`pkexec`)
installed.

### Trying it without VeraCrypt

The mock backend keeps everything in memory. It accepts any existing file as
a volume, and the password is `test`:

```bash
CRYPTDECK_BACKEND=mock cargo run
```

The [user guide](docs/usage.md#environment-variables) lists all environment variables.

### Translations

To add a language,
add its code next to `en` and `de` under every key in
`crates/cryptdeck-gui/locales/app.yml` and
`crates/cryptdeck-core/locales/core.yml`. A test fails if any text used by
the app is missing in a language.

### Dependency checks

Every push, and a weekly scheduled run, checks the Rust dependencies with
[cargo-deny](https://embarkstudios.github.io/cargo-deny/) against
`deny.toml`: known vulnerabilities (RustSec), yanked crates, licenses, and
crate sources. Run it locally with `cargo deny check`. GitHub Actions are
pinned to commit hashes, which Dependabot keeps up to date.

### Layout

```
crates/
  cryptdeck-core/   Backend trait, VeraCrypt CLI backend, mock backend
  cryptdeck-gui/    iced desktop app (binary: cryptdeck)
assets/             App icon (SVG source and rendered PNG, ICO, RGBA)
packaging/          AppImage, macOS .app/.dmg, and release notes
```

## Releases

Changes are listed in the [changelog](CHANGELOG.md). See [Releases](docs/deployment.md) for publishing a version and
the Flatpak build.

## Documentation

| Document | Contents |
|---|---|
| [User guide](docs/usage.md) | Languages, locking, tray, updates and settings |
| [Architecture](docs/architecture.md) | Backends and platform support |
| [Releases](docs/deployment.md) | Publishing a version, Flatpak and licence notices |
| [Roadmap](docs/roadmap.md) | Planned and completed work |
| [Changelog](CHANGELOG.md) | Changes in each version |
| [Privacy policy](PRIVACY.md) | What is stored and sent |
| [Security policy](SECURITY.md) | How to report a vulnerability |
| [Security review](docs/security-review.md) | Findings, their status and residual risks |

## Security

See the [security policy](SECURITY.md) to report a vulnerability. The [security review](docs/security-review.md) lists
fixed and open findings. Known limitations are listed below.

### Security notes

- **Windows, up to and including 0.4.2:** Cryptdeck passes the password on VeraCrypt.exe's command line. While it runs
  (a second or two), other programs running as you, and administrators, can read it, and monitoring tools that log
  process command lines may record it. Keep this in mind on a shared or managed (work) PC.
- **Windows, from 0.4.3:** you enter the password in VeraCrypt's own dialog after clicking **Unlock**. Cryptdeck
  doesn't receive it and never puts it on the command line. With keyfiles, VeraCrypt tries them alone first.
- With udisks2, the password goes to the udisks service over the local
  system D-Bus, and Cryptdeck never runs anything as root to unlock or
  lock. The only exception is the one-time **Turn on VeraCrypt support**,
  which runs `pkexec /bin/sh -c` with a fixed command that creates
  `/etc/udisks2/tcrypt.conf` and restarts udisks2. Keyfiles are
  read by Cryptdeck and passed by content (keyfile folders aren't
  supported there).
- With the VeraCrypt CLI, the password is written to VeraCrypt's stdin
  (`--stdin`), so it never appears in the process list or in shell history.
- Inside Cryptdeck, the password is held in `secrecy`/`zeroize` types and
  wiped after a successful mount. The text input and the D-Bus library make
  more copies of passwords and keyfiles. Cryptdeck overwrites all memory it
  frees, so these copies go too once they're no longer needed. Copies on the
  stack or in swap space aren't covered, so use encrypted swap. Core dumps
  are turned off on Linux and macOS.
- With the VeraCrypt CLI, mounting needs root. When Cryptdeck isn't running as root, it runs
  `veracrypt` through `pkexec`, which shows your desktop's polkit password
  dialog. A dedicated, narrowly scoped helper with its own polkit policy is
  on the roadmap.
- Before running anything as root, Cryptdeck checks that the `veracrypt`
  binary is owned by root and not writable by other users. On Linux it must
  also be in a system folder such as `/usr/bin`, with root-owned parents,
  so a program running as you can't plant a fake `veracrypt` (for example in
  `~/.local/bin`) and gain root the next time you authenticate. `pkexec` is
  only ever taken from `/usr/bin` or `/bin`, never from your `PATH`.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Cryptdeck runs VeraCrypt as a separate program and contains no VeraCrypt
code, so VeraCrypt's licenses (Apache 2.0 and the TrueCrypt License 3.0) do
not apply to it.

The downloads also contain the open-source Rust crates Cryptdeck is built
from. Their licenses and notices are in `THIRD-PARTY-LICENSES.html`, which
comes with every download (in the AppImage and Flatpak under
`share/licenses/`, on macOS in `Cryptdeck.app/Contents/Resources`).

"VeraCrypt" is a name of IDRIX, used here only to say what Cryptdeck works
with. Cryptdeck is not affiliated with or endorsed by IDRIX or the
VeraCrypt project.
