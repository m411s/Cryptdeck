# Security review

**Last reviewed:** 2026-12-23 · **Commit:** `1499376` (0.4.5) · **Open findings:** 1 Low, 1 Info

To report a vulnerability, see the [security policy](../SECURITY.md).

## Scope and limits

Reviewed by reading the code: both crates, the updater, packaging, the Flatpak manifest, the release workflow and the repository settings. Two suspected problems were reproduced in a separate copy (SEC-006 and SEC-010).

Not covered:

- Tests on Windows or macOS, and nothing ran as root. The initial review unlocked no volume; one test volume was used later, on Linux with udisks2 (SEC-014).
- VeraCrypt, udisks2, cryptsetup and polkit themselves.
- The source code of dependencies. The weekly `cargo-deny` check passed on 2026-12-21.

## Threat model

- **Assets:** passwords, keyfiles, the contents of unlocked volumes, root rights, and the list of volumes.
- **Untrusted input:** volumes and file names from other people, downloads from GitHub, environment variables, and answers from tools and system services.
- **Attackers:** other users of the computer, someone who supplies a volume, and someone who manipulates a release or a build tool.
- **Limited protection:** a program already running as the user can usually read the password as it's typed. Cryptdeck should still not make it easier to gain root rights.

## Result

No open Critical or High findings. The most serious one, SEC-014, was found later in a test with a real volume: up to 0.4.4, Cryptdeck didn't lock volumes unlocked through udisks2. Cryptdeck does no cryptography itself, keeps passwords off the command line on Linux and uses udisks2 without root rights by default. SEC-001, SEC-002, SEC-003, SEC-004, SEC-006 and SEC-007 are fixed in version 0.4.3. SEC-008, SEC-010 and SEC-011 are fixed in version 0.4.4, SEC-005 and SEC-014 in version 0.4.5. SEC-013 was fixed in the repository settings. Older versions are still affected, so please update.

## Findings

Severity: **Critical**, **High**, **Medium**, **Low**, **Info**. Status: **Open**, **Fixed**, **Accepted**, **Rejected**. IDs are permanent.

| ID | Finding | Severity | Status | Action | Evidence |
|---|---|---|---|---|---|
| [SEC-001](#sec-001-windows-password-on-the-command-line) | Windows password on the command line | Medium | Fixed | Leave password entry to VeraCrypt's own dialog | `16df4eb`, test `native_prompt_never_receives_a_password_argument` |
| [SEC-002](#sec-002-veracrypt-cli-mounts-allow-setuid-programs) | VeraCrypt CLI mounts allow setuid programs | Medium | Fixed | Mount with `nosuid,nodev` | Tests `mount_args_never_contain_password`, `mount_args_defaults_avoid_prompts` |
| [SEC-003](#sec-003-automatic-locking-fails-with-the-veracrypt-cli) | Automatic locking fails with the VeraCrypt CLI | Medium | Fixed | Show automatic locking as unavailable with this backend | Tests `does_not_watch_when_locking_needs_a_password`, `locks_unattended_only_without_a_password_dialog` |
| [SEC-004](#sec-004-release-build-runs-an-unverified-download) | Release build runs an unverified download | Medium | Fixed | Pin appimagetool and the AppImage runtime by version and SHA-256 | `build-appimage.sh`; a wrong checksum stops the build |
| [SEC-005](#sec-005-downloads-are-not-signed) | Downloads are not signed | Medium | Fixed | Verify a signature in the updater, with a key kept outside GitHub | Tests in `signature.rs`, `refuses_an_unsigned_release_before_downloading` |
| [SEC-006](#sec-006-root-ownership-check-can-be-deceived) | Root ownership check can be deceived | Low | Fixed | Accept `veracrypt` only from fixed system folders | Tests `trusts_only_the_system_program_folders`, `refuses_root_owned_files_elsewhere`; FUSE image now refused |
| [SEC-007](#sec-007-update-can-replace-another-apps-appimage) | Update can replace another app's AppImage | Low | Fixed | Use `APPIMAGE` only when Cryptdeck runs from that AppImage | Test `only_our_own_appimage_counts` |
| [SEC-008](#sec-008-volume-list-may-be-readable-by-other-users) | Volume list may be readable by other users | Low | Fixed | Create the config folder with mode 0700 and files with 0600 | Tests `saved_files_are_private`, `tightens_files_from_earlier_versions` |
| [SEC-009](#sec-009-password-and-keyfile-copies-stay-in-memory) | Password and keyfile copies stay in memory | Low | Open | Overwrite freed memory and turn off core dumps | Tests `freed_memory_is_wiped`, `dbus_messages_are_wiped`, `a_crash_leaves_no_core_dump`; not released yet |
| [SEC-010](#sec-010-volume-list-of-the-veracrypt-cli-can-be-misread) | Volume list of the VeraCrypt CLI can be misread | Info | Fixed | Recognise the device by its full name, from the end of the line | Test `parses_paths_that_contain_a_device_name` |
| [SEC-011](#sec-011-test-switches-work-in-release-builds) | Test switches work in release builds | Info | Fixed | Compile them only into debug builds | `udisks.rs` `stand_in_service`, `autolock.rs` `connect` |
| [SEC-012](#sec-012-flatpak-has-write-access-to-the-home-folder) | Flatpak has write access to the home folder | Info | Open | Let users limit access to one folder | `io.github.m411s.Cryptdeck.yml` |
| [SEC-013](#sec-013-github-accepts-any-action) | GitHub accepts any action | Info | Fixed | Allow only selected actions and require SHA pinning | Repository settings on 2026-12-23 |
| [SEC-014](#sec-014-volumes-unlocked-through-udisks2-arent-locked) | Volumes unlocked through udisks2 aren't locked | High | Fixed | Recognise VeraCrypt volumes by the type udisks gives them | Tests `lists_unlocked_veracrypt_volumes`, `skips_other_encrypted_devices`, `unlocks_and_locks_a_real_volume` |

### SEC-001: Windows password on the command line

Up to and including 0.4.2, Cryptdeck starts VeraCrypt.exe with `/password <password>`. While VeraCrypt runs, other programs of the same user and administrators can read the command line. Tools that log process command lines may store the password permanently.

**Fix (0.4.3):** VeraCrypt's own dialog asks for the password, and Cryptdeck never receives it. The arguments are tested. This review doesn't include a test on a real Windows system. If you used 0.4.2 or older on a shared or monitored PC, consider changing the volume password.

### SEC-002: VeraCrypt CLI mounts allow setuid programs

In 0.4.2, the VeraCrypt CLI backend mounts as root through `pkexec` and passes no file system options. VeraCrypt adds none for file systems with Unix permissions, such as ext4. A volume prepared by someone else can therefore contain a setuid-root program or a device node. Any local program that runs it after the volume is unlocked gets root rights. The udisks2 backend is not affected in its default configuration, because udisks2 mounts with `nosuid` and `nodev`.

**Fix (0.4.3):** Cryptdeck always passes `--fs-options=nosuid,nodev` on Linux. The arguments are tested; a mount with a prepared volume is not.

### SEC-003: Automatic locking fails with the VeraCrypt CLI

With the VeraCrypt CLI backend, locking runs through `pkexec`, and polkit's default (`auth_admin`) asks for an administrator password every time. When the computer goes to sleep or the screen locks, nobody can answer. logind only delays sleep for a few seconds, so the volumes stay unlocked and their keys stay in memory. In 0.4.2, settings still show the option as available and on by default for sleep.

**Fix (0.4.3):** With this backend, settings show automatic locking as unavailable and explain why, and Cryptdeck no longer opens a password dialog when the screen locks or the computer goes to sleep. Volumes must be locked by hand until the planned polkit helper exists. If the sleep inhibitor can't be taken, settings say so.

### SEC-004: Release build runs an unverified download

Up to 0.4.2, the release workflow downloads `appimagetool` and the AppImage runtime from the moving `continuous` releases. It logs their checksums but doesn't compare them, because no `*_SHA256` variable is set. The tool runs in the job that also produces the .deb and the tarball, and the runtime becomes part of every AppImage. A manipulated upstream file would reach users with a valid entry in `SHA256SUMS.txt`.

**Fix (0.4.3):** The build script uses appimagetool 1.9.1 and runtime 20251108 with fixed checksums and stops if one differs. Other architectures need local copies of both files.

### SEC-005: Downloads are not signed

The updater takes the package and `SHA256SUMS.txt` from the same GitHub release. The checksum detects damaged downloads, but not a release changed by someone with access to the GitHub account or a token with write access. Releases can be changed afterwards (immutable releases are off). Up to 0.4.4, there are no attestations, and the HTTP client doesn't enforce HTTPS for redirects.

**Fix (0.4.5):** The maintainer signs `SHA256SUMS.txt` with an Ed25519 key kept outside GitHub, and the updater refuses releases without a valid signature. Two public keys are built in, so one lost key doesn't end updates. The release workflow only prepares a draft and attests all packages; the signing script checks both before it signs. The updater accepts only HTTPS, also for redirects. Published releases can't be changed (immutable releases are on).

Versions up to 0.4.4 don't check the signature, so the update to 0.4.5 still relies on GitHub alone. macOS and Windows builds have no developer certificate.

### SEC-006: Root ownership check can be deceived

Before running `veracrypt` as root, Cryptdeck 0.4.2 checks the owner of the file and its folder. It doesn't check the folders above or the type of file system. A FUSE image mounted by a normal user can claim that its files belong to root, and the check then accepts them. This was reproduced. Such a program could swap the file while the password dialog is open, so that `pkexec` runs something else. That second step was not tested. An attacker needs to run programs as the user already and to influence `PATH` or `CRYPTDECK_VERACRYPT`, and the user must enter the administrator password.

**Fix (0.4.3):** On Linux, `veracrypt` runs as root only directly from `/usr/bin`, `/usr/sbin`, `/usr/local/bin`, `/usr/local/sbin`, `/bin` or `/sbin`, and every parent folder must belong to root and not be writable by others. The FUSE image from the review is refused. macOS still checks only the file and its folder; this matters only when Cryptdeck itself runs as root.

### SEC-007: Update can replace another app's AppImage

Cryptdeck 0.4.2 trusts the `APPIMAGE` environment variable. Programs started from another AppImage, for example a terminal, inherit it. If Cryptdeck from the .deb or tarball is started that way, **Update now** overwrites the other app's file. At every start, Cryptdeck also deletes files next to it that end in `.old`, `.new` or `.download`, and **Start at login** points to the wrong program. Found in the code, not reproduced with a release build.

**Fix (0.4.3):** The updater, the cleanup at start and **Start at login** use `APPIMAGE` only when the running program lies inside `APPDIR`. Checked with inherited variables: the other app's files stay untouched.

### SEC-008: Volume list may be readable by other users

Up to 0.4.3, `volumes.json` and `update.log` get the default permissions of the system. Where home and `~/.config` are open to others, other local users can see which files are encrypted volumes. Passwords are not affected.

**Fix (0.4.4):** Only the user can read the files, and a new config folder has mode 0700. At start, Cryptdeck tightens existing files and its own config folder. A folder set with `CRYPTDECK_CONFIG_DIR` keeps its permissions if it already exists.

### SEC-009: Password and keyfile copies stay in memory

Up to 0.4.5, the README names only the copy in iced's text input. With udisks2 there are more: the contents of keyfiles are copied into plain vectors, and the D-Bus message contains the password and the keyfiles. None of them are wiped. They can end up in swap space or in a core dump after a crash.

**Fix (not released yet):** Cryptdeck overwrites all heap memory when it's freed, including the copies made by iced and zbus. The tests search the memory of the running process for a test password, and they fail without the fix. On Linux and macOS, the core dump limit prevents dumps. `PR_SET_DUMPABLE` isn't used, because desktop portals then refuse requests from Cryptdeck, which breaks file dialogs.

Copies on the stack or in swap space can remain, and so can copies held by udisks2 or VeraCrypt. While a volume is being unlocked, the password is in memory.

### SEC-010: Volume list of the VeraCrypt CLI can be misread

Up to 0.4.3, a volume path that contains ` /dev/` is split at the wrong place. Cryptdeck then shows a wrong volume and folder, and **Open** and **Lock** act on the wrong path. **Lock all** is not affected.

**Fix (0.4.4):** Cryptdeck looks for `/dev/mapper/veracrypt` with the number of the slot, from the end of the line. Without such a device, as on macOS, the last ` /dev/` counts.

### SEC-011: Test switches work in release builds

Up to 0.4.3, `CRYPTDECK_UDISKS_BUS=session` sends the password to a service on the session bus, which any program of the user can provide. `CRYPTDECK_LOGIN1_BUS` does the same for lock events. An attacker who can set these variables usually has other ways to get the password.

**Fix (0.4.4):** Only debug builds contain both variables.

### SEC-012: Flatpak has write access to the home folder

`--filesystem=home` lets a compromised Cryptdeck change files such as `~/.bashrc` and so leave the sandbox. Write access is needed for volumes, but not for the whole home folder.

Handing over single files through the file chooser portal doesn't work. This was tested on 2026-12-23 with a real volume, udisks 2.11.2 and the freedesktop 25.08 runtime: udisks2 creates the loop device but doesn't recognise a file from the document store. It gives up with a timeout and leaves the loop device behind. Access to a single folder works, without access to the rest of the home folder.

**Recommendation:** Keep access to the home folder as the default, so that volumes work wherever they are. The README explains how to limit it to one folder. Check the portal again when udisks2 changes.

### SEC-013: GitHub accepts any action

Up to 2026-12-22, all actions in the workflows are pinned to commits, but the repository settings don't enforce it (`allowed_actions: all`, `sha_pinning_required: false`).

**Fix (2026-12-23):** The settings allow only GitHub's own actions and the five others in use, and require SHA pinning. This also applies to actions used by other actions. A workflow with a new action needs a change in the settings first.

### SEC-014: Volumes unlocked through udisks2 aren't locked

Up to 0.4.4, Cryptdeck expects udisks2 to report no type for VeraCrypt volumes. udisks2 reports `crypto_TCRYPT` after unlocking, in every version checked from 2.9.4 to 2.11.2. Cryptdeck then doesn't list the unlocked volume. **Lock**, **Lock all** and automatic locking skip it, so it stays open although it looks locked. The check for volumes that are already unlocked fails too: the same file could be unlocked and mounted for writing twice, which can damage its file system. Both were reproduced with a real volume. This affects the default backend on Linux.

**Fix (0.4.5):** Cryptdeck recognises VeraCrypt volumes by this type, or by the name udisks2 gives the unlocked device. Other encrypted devices are still skipped. A test unlocks, lists and locks a real volume. It needs udisks2, so it doesn't run in CI.

## Existing controls

- Linux: the password goes to VeraCrypt through standard input or to udisks2 over the system bus, never through arguments.
- Programs are started with argument lists. The only shell command is fixed and contains no user input.
- `pkexec` is only used from `/usr/bin` or `/bin`.
- Passwords in Cryptdeck's own types are wiped when dropped and hidden in debug output. Closing the window to the tray drops a half-typed password.
- Updates use HTTPS with the system's certificates, check the signature and SHA-256 before installing, accept only newer versions and restore the old file if replacing fails.
- Input is checked for length, line breaks, PIM range and commas in keyfile names.
- Workflows have read-only rights by default, pin actions to commits and pass input through environment variables. Dependencies are checked for known vulnerabilities, licences and sources.
- Secret scanning, push protection and private vulnerability reporting are on.

## Residual risks

These are documented limits, not formally accepted.

- Opening the outer volume without hidden volume protection can destroy data in a hidden volume. Protection is on the [roadmap](roadmap.md).
- Volumes stay unlocked after quitting Cryptdeck.
- Direct pushes to `main` are possible, and a changed version number there starts a build. Nothing is published without the signing key.

## History

| Date | Scope | Commit |
|---|---|---|
| 2026-12-22 | Initial review | `f0a4015` |
| 2026-12-22 | SEC-002, SEC-003, SEC-004, SEC-006 and SEC-007 fixed | `1cab330` |
| 2026-12-22 | SEC-001 and the fixes above released in 0.4.3, open findings checked again | `24a08c7` |
| 2026-12-23 | SEC-008, SEC-010 and SEC-011 fixed, released in 0.4.4 | `d03fbc7` |
| 2026-12-23 | SEC-005 fixed, released in 0.4.5 | `1499376` |
| 2026-12-23 | SEC-009 fixed, not released yet | `f9c90cf` |
| 2026-12-23 | SEC-013 fixed | Repository settings |
| 2026-12-23 | SEC-014 found and fixed, released in 0.4.5 | Branch `fix/udisks-unlocked-volumes` |
