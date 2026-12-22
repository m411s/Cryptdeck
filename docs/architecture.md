# Architecture

Cryptdeck doesn't implement any cryptography. It drives an existing, audited
tool as a separate process:

| Platform | Backend | Status |
| --- | --- | --- |
| Linux | udisks2 (the service behind GNOME Disks and KDE's file manager), which uses `cryptsetup`; no VeraCrypt install needed | Default when udisks 2.9+ is running; needs [one-time setup](../README.md#udisks2-setup-linux) on some distributions |
| Linux | `veracrypt --text` CLI, password passed on stdin | Fallback |
| macOS | `veracrypt --text` CLI | Planned (should need little work) |
| Windows | `VeraCrypt.exe` to unlock and lock; the VeraCrypt driver to list unlocked volumes | New: needs VeraCrypt installed |

Each backend implements the `Backend` trait in `cryptdeck-core`, and the GUI
only talks to that trait.

With udisks2, volumes are mounted as you, under `/run/media/<you>`, like a
USB stick, so you can write to them. Your desktop's polkit rules decide
whether an admin password is needed; for your own container files it
usually isn't. udisks always chooses the mount folder, so "Unlock to
folder" isn't offered with it.

For how passwords and root rights are handled, see the [security notes](../README.md#security-notes).
