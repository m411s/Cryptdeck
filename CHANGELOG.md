# Changelog

All notable changes to Cryptdeck. Versions follow [Semantic Versioning](https://semver.org). Entries up to 0.4.2 were
added on 2026-12-22 from the Git history. Dates are those of the release tags.

## Unreleased

## 0.4.6 — 2026-12-28

- **Security (Linux):** another program can no longer cut Cryptdeck off from D-Bus with a message that has an unknown
  header field (zbus 5.19.1, RUSTSEC-2026-0724).

## 0.4.5 — 2026-12-23

- **Security (Linux with udisks2):** unlocked volumes appear in the list again and can be locked. Up to 0.4.4, Cryptdeck
  didn't recognise them after unlocking: **Lock all** and automatic locking skipped them, and the same volume could be
  unlocked twice, which can damage its files. **Volumes unlocked with an earlier version may still be open:** check them
  after updating.
- **Security:** updates are signed with a key that isn't stored on GitHub. Cryptdeck installs an update only if the
  signature is right.
- **Security:** downloads have a signed build provenance. It shows that GitHub Actions built them from this repository
  ([how to check](docs/deployment.md#check-a-download)).
- **Security:** Cryptdeck overwrites all memory it frees, including the copies of passwords and keyfiles that libraries
  make. On Linux and macOS, a crash no longer writes its memory to a core dump.
- **Security:** the updater refuses redirects to unencrypted addresses.

## 0.4.4 — 2026-12-23

- **Security (Linux, macOS):** only you can read the volume list, the settings and the update log. Files from earlier
  versions are changed at the next start.
- **Security (Linux):** environment variables for testing can no longer send the password to a stand-in service.
- **Fix (VeraCrypt CLI):** volumes and folders with ` /dev/` in their path are listed correctly.

## 0.4.3 — 2026-12-22

- **Security (Windows):** you enter the password in VeraCrypt's own dialog. Cryptdeck no longer passes it on
  VeraCrypt.exe's command line, where other programs could read it. If you used an earlier version on a
  shared or managed PC, consider changing the volume password.
- **Security (Linux, VeraCrypt CLI):** programs and device files in a volume can no longer gain root rights (`nosuid`,
  `nodev`), and `veracrypt` runs as administrator only from system folders such as `/usr/bin`.
- **Changed (Linux, VeraCrypt CLI):** automatic locking is shown as unavailable, because locking asks for your
  administrator password. Settings also say when the system doesn't wait for Cryptdeck before it goes to sleep.
- **Fix (Linux):** Cryptdeck no longer updates or autostarts another app's AppImage when it was started from that app.
- AppImages are built with fixed, checked versions of appimagetool and the AppImage runtime.

## 0.4.2 — 2026-12-12

- Failed update checks, new versions found and installs are written to `update.log` in the config folder.

## 0.4.1 — 2026-12-11

- Dependency updates, including a move off a yanked version of `owned_ttf_parser`.

## 0.4.0 — 2026-12-10

- **Update checks:** Cryptdeck asks GitHub for the latest release and shows a banner when there is one. The AppImage, the
  Linux tarball and the Windows version can update themselves after checking the download against `SHA256SUMS.txt`. You
  can turn the checks off in Settings.
- **Fix (Linux):** programs started by Cryptdeck no longer inherit its open file handles, which kept an old AppImage
  mounted after an update.
- **Security:** update `serde_json` for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.

## 0.3.0 — 2026-11-27

- **Start at login** setting (Linux).
- Each release includes a `.deb` package.

## 0.2.0 — 2026-11-27

- No changes to the app.

## 0.1.2 — 2026-11-22

- Every download includes the licences of the third-party components.
- Add a disclaimer and a privacy policy.

## 0.1.1 — 2026-11-21

- **udisks2 backend (Linux)**, used by default where available. VeraCrypt doesn't need to be installed, and unlocking
  doesn't need root.
- Cryptdeck detects when udisks2's VeraCrypt support is off and offers to turn it on.
- **Windows backend** using VeraCrypt.
- System tray icon (Linux).
- Lock volumes automatically on sleep and when the screen locks (Linux).
- Hidden volumes.
- German translation.
- Flatpak bundle.
- New look with a light, dark or system theme.

## 0.1.0 — 2026-11-08

- First release: unlock and lock VeraCrypt volumes on Linux through the VeraCrypt CLI, with PIM, keyfiles and read-only
  mode. Added volumes are remembered.
- Builds for Linux, macOS and Windows.
