# User guide

To install Cryptdeck and unlock your first volume, see the [quick start](../README.md#quick-start).

## Languages

Cryptdeck is available in English and German, and follows your system
language (set `CRYPTDECK_LANG=de` or `en` to choose).

## Automatic locking (Linux)

Under **Settings**, Cryptdeck can lock all volumes when the computer goes to
sleep (on by default) or when the screen locks (off by default). It asks the
system to wait a moment before sleeping, locks the volumes, then lets it
sleep. This works while the window is closed, as long as Cryptdeck is
running in the tray. Volumes with files still open can't be locked; you'll
see a message if that happens. It needs systemd-logind, which almost every
Linux distribution uses.

With the VeraCrypt CLI backend, automatic locking isn't available: locking
asks for your administrator password. Lock your volumes yourself before you
leave the computer.

## System tray (Linux)

On desktops with a system tray, Cryptdeck adds an icon there. Its menu
unlocks, opens and locks your volumes, and closing the window keeps
Cryptdeck running in the tray; choose **Quit Cryptdeck** from the menu to
exit. KDE, Xfce, Cinnamon, MATE and Ubuntu's GNOME show it out of the box.
On other GNOME setups, install the "AppIndicator and KStatusNotifierItem
Support" extension. Without a tray, closing the window quits as usual.

## Updates

Cryptdeck checks GitHub for a new release shortly after it starts and every
six hours. When there is one, it shows a banner. The AppImage, the Linux
tarball and the Windows zip can update themselves: **Update now** downloads
the new version, checks that the maintainer signed it, swaps it in and
restarts Cryptdeck (unlocked volumes stay unlocked). If the signature is
missing or wrong, Cryptdeck keeps the current version and says so. The .deb and the
macOS app link to the release page instead. The Flatpak doesn't check:
Flatpak updates it.

If a check or an update fails, the reason is also written to `update.log`
in the config folder (`~/.config/cryptdeck` on Linux).

## Environment variables

| Variable | Effect |
| --- | --- |
| `CRYPTDECK_BACKEND=udisks`, `veracrypt` or `mock` | Force a backend (`mock` is an in-memory demo) |
| `CRYPTDECK_VERACRYPT=/path/to/veracrypt` | Use a specific `veracrypt` binary (on Linux it must be root-owned and in a system folder such as `/usr/local/bin` to mount) |
| `CRYPTDECK_THEME=light` or `dark` | Use light or dark for this run, whatever is picked in the app |
| `CRYPTDECK_LANG=de` or `en` | Override the system language |
| `CRYPTDECK_CONFIG_DIR=/path` | Keep the saved volume list somewhere else |

The saved volume list is `volumes.json` in your config folder:
`~/.config/cryptdeck` on Linux, `~/Library/Application Support/cryptdeck`
on macOS, and `%APPDATA%\cryptdeck` on Windows.
