# Privacy policy

*Last updated: 2026-12-23*

Cryptdeck is an open-source desktop app for VeraCrypt volumes. It's a
volunteer project, not a company, and it has no servers of its own.

## In short

- **Cryptdeck collects nothing.** No telemetry, analytics, crash reports,
  advertising, tracking or accounts.
- **The only network connection Cryptdeck makes on its own is the update
  check**: it asks GitHub for the latest release. You can turn it off in
  Settings.
- **Cryptdeck never saves passwords, PIMs or keyfile contents.** They're
  only kept in memory to unlock a volume, and wiped once it's unlocked
  (with one limit, see [Security notes](README.md#security-notes) in the README).
- **Everything Cryptdeck stores stays on your computer.**

## What Cryptdeck stores

In your config folder (`~/.config/cryptdeck` on Linux,
`~/Library/Application Support/cryptdeck` on macOS, `%APPDATA%\cryptdeck` on
Windows, or `CRYPTDECK_CONFIG_DIR`):

| File | What's in it |
| --- | --- |
| `volumes.json` | The locations of the volumes you added (their paths, nothing else). **Forget** removes a volume from it. |
| `settings.json` | Your settings: lock on sleep, lock on screen lock, start at login, light or dark appearance, update checks. |
| `update.log` | What happened with updates: when a new version was found or installed, and why a check or an update failed, with the time and version. It's kept below 512 KB (`update.log.old` holds the previous part). |

Delete the folder to remove everything Cryptdeck has stored.

## Where your password goes

Cryptdeck hands your password to the tool that unlocks the volume, on your
own computer, and nowhere else:

| Backend | How |
| --- | --- |
| udisks2 (Linux) | Over the local system D-Bus to the udisks service. |
| VeraCrypt CLI (Linux, macOS) | On VeraCrypt's standard input. |
| Windows, up to and including 0.4.2 | On VeraCrypt.exe's command line, which other programs on the same PC can briefly see (see [Security notes](README.md#security-notes)). |
| Windows, from 0.4.3 | Entered directly in the VeraCrypt dialog. Cryptdeck does not receive it. |

## Update checks

Unless you turn off **Check for new versions automatically** in Settings,
Cryptdeck asks GitHub's API
(`https://api.github.com/repos/m411s/Cryptdeck/releases/latest`) for the
latest release about a minute after it starts and every six hours after
that. The request carries Cryptdeck's version number (in the User-Agent)
and, like any connection, your IP address. Nothing about you, your volumes
or your settings is sent. **Check now** does the same on demand.

If you choose **Update now**, Cryptdeck downloads the new version, its
checksum file and the signature from the same GitHub release. The Flatpak never checks: Flatpak
updates it. What GitHub collects is covered by
[GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

## When something leaves the app

Apart from the update check, only when you ask for it:

- **Get VeraCrypt** opens VeraCrypt's download page
  (`https://www.veracrypt.fr/en/Downloads.html`) in your web browser. What
  that site collects is covered by its own policies.
- **Open** shows an unlocked volume in your file manager.
- **Release page** opens Cryptdeck's latest release on GitHub in your web
  browser.

What udisks2, VeraCrypt, polkit and your operating system do is up to them.

## Changes

Changes to this policy are made in this file, so its history shows every
version.

## Contact

Questions: open an issue at <https://github.com/m411s/Cryptdeck/issues>.
For security problems, see [SECURITY.md](SECURITY.md).
