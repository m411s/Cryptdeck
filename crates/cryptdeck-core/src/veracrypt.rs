//! Backend that drives the `veracrypt` command-line tool in text mode.
//!
//! Works on Linux and macOS, where VeraCrypt ships a scriptable CLI. The
//! password is written to the child's stdin (`--stdin`), so it never appears
//! in the process list.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use crate::{Backend, Error, MountRequest, MountedVolume, Result};

/// How to obtain root for operations that need it (mount / dismount).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elevation {
    /// Run `veracrypt` directly. Use when already root, or on platforms where
    /// the CLI elevates by itself.
    None,
    /// Wrap the command in `pkexec`, which shows the desktop's polkit
    /// authentication dialog.
    Pkexec,
}

impl Elevation {
    /// Sensible default for the current process.
    pub fn detect() -> Self {
        if cfg!(target_os = "linux") && !is_root() {
            Elevation::Pkexec
        } else {
            Elevation::None
        }
    }
}

#[derive(Debug, Clone)]
pub struct VeraCryptCli {
    binary: OsString,
    elevation: Elevation,
}

impl Default for VeraCryptCli {
    fn default() -> Self {
        Self::new()
    }
}

impl VeraCryptCli {
    pub fn new() -> Self {
        Self {
            binary: std::env::var_os("CRYPTDECK_VERACRYPT").unwrap_or_else(|| "veracrypt".into()),
            elevation: Elevation::detect(),
        }
    }

    pub fn with_elevation(mut self, elevation: Elevation) -> Self {
        self.elevation = elevation;
        self
    }

    fn resolve_binary(&self) -> Result<PathBuf> {
        find_executable(&self.binary)
            .ok_or_else(|| Error::NotInstalled(self.binary.to_string_lossy().into_owned()))
    }

    /// Build a command, optionally elevated.
    fn command(&self, elevated: bool) -> Result<Command> {
        let binary = self.resolve_binary()?;
        let mut cmd = if elevated && (self.elevation == Elevation::Pkexec || is_root()) {
            // This binary is about to run as root, so make sure nobody but
            // root could have replaced it (e.g. a copy in ~/.local/bin).
            let binary = binary.canonicalize()?;
            ensure_trusted(&binary)?;
            if self.elevation == Elevation::Pkexec {
                let mut cmd = Command::new(trusted_pkexec()?);
                // pkexec requires an absolute program path.
                cmd.arg(binary);
                cmd
            } else {
                Command::new(binary)
            }
        } else {
            Command::new(binary)
        };
        // Keep messages in English so they can be matched reliably.
        cmd.env("LC_ALL", "C");
        Ok(cmd)
    }

    fn run(&self, elevated: bool, args: &[OsString], stdin: Option<&[u8]>) -> Result<Output> {
        let mut cmd = self.command(elevated)?;
        cmd.args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn()?;
        if let Some(data) = stdin {
            let mut pipe = child.stdin.take().expect("stdin was piped");
            // A write error here usually means the child exited early; its
            // stderr will explain why, so let wait_with_output report it.
            let _ = pipe.write_all(data);
            drop(pipe);
        }
        let output = child.wait_with_output()?;

        if output.status.success() {
            return Ok(output);
        }
        if elevated && self.elevation == Elevation::Pkexec {
            // pkexec: 126 = dialog dismissed, 127 = not authorized.
            if let Some(126 | 127) = output.status.code() {
                return Err(Error::AuthCancelled);
            }
        }
        Err(crate::error::classify(error_message(&output)))
    }
}

impl Backend for VeraCryptCli {
    fn name(&self) -> &str {
        "VeraCrypt CLI"
    }

    fn check(&self) -> Result<String> {
        let out = self.run(false, &args(&["--text", "--version"]), None)?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    fn list(&self) -> Result<Vec<MountedVolume>> {
        match self.run(
            false,
            &args(&["--text", "--non-interactive", "--list"]),
            None,
        ) {
            Ok(out) => Ok(parse_list(&String::from_utf8_lossy(&out.stdout))),
            Err(Error::CommandFailed(msg)) if msg.contains("No volumes mounted") => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn mount(&self, request: &MountRequest) -> Result<()> {
        request.validate()?;
        let args = mount_args(request)?;

        let password = request.password.expose_secret().as_bytes();
        let mut stdin = Zeroizing::new(Vec::with_capacity(password.len() + 1));
        stdin.extend_from_slice(password);
        stdin.push(b'\n');

        self.run(true, &args, Some(&stdin))?;
        Ok(())
    }

    fn dismount(&self, volume: &MountedVolume) -> Result<()> {
        let mut a = args(&["--text", "--non-interactive", "--dismount"]);
        a.push(volume.volume.clone().into_os_string());
        self.run(true, &a, None)?;
        Ok(())
    }

    fn dismount_all(&self) -> Result<()> {
        self.run(
            true,
            &args(&["--text", "--non-interactive", "--dismount"]),
            None,
        )?;
        Ok(())
    }

    fn can_lock_unattended(&self) -> bool {
        self.elevation != Elevation::Pkexec
    }
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// Build the argument list for a mount. Kept separate so it can be unit tested.
///
/// `req.hidden` needs no flag: VeraCrypt tries the hidden volume's header
/// with the password by itself.
pub(crate) fn mount_args(req: &MountRequest) -> Result<Vec<OsString>> {
    let mut a = args(&[
        "--text",
        "--non-interactive",
        "--stdin",
        "--protect-hidden=no",
    ]);

    // Always pass PIM and keyfiles explicitly so VeraCrypt never prompts.
    a.push(format!("--pim={}", req.pim.unwrap_or(0)).into());

    let mut keyfiles = OsString::new();
    for (i, kf) in req.keyfiles.iter().enumerate() {
        if i > 0 {
            keyfiles.push(",");
        }
        keyfiles.push(absolute(kf)?);
    }
    a.push("--keyfiles".into());
    a.push(keyfiles);

    if req.read_only {
        a.push("--mount-options=ro".into());
    }

    // Files in a volume must not grant root or act as devices, whoever made
    // the volume. udisks sets the same options by itself.
    if cfg!(target_os = "linux") {
        a.push("--fs-options=nosuid,nodev".into());
    }

    // Absolute paths always start with '/', so they can't be mistaken for options.
    a.push(absolute(&req.volume)?.into_os_string());
    if let Some(mp) = &req.mount_point {
        a.push(absolute(mp)?.into_os_string());
    }
    Ok(a)
}

fn absolute(path: &Path) -> Result<PathBuf> {
    Ok(std::path::absolute(path)?)
}

/// Parse `veracrypt --text --list` output. Each line looks like:
///
/// ```text
/// 1: /home/me/vault.hc /dev/mapper/veracrypt1 /media/veracrypt1
/// ```
///
/// Paths may contain spaces, so the virtual device is used as the separator.
/// Paths may also contain ` /dev/`, so on Linux it's recognised by its full
/// name, which includes the slot. Elsewhere it's the last ` /dev/`. Searching
/// from the end matters because volumes may be named by other people.
pub(crate) fn parse_list(output: &str) -> Vec<MountedVolume> {
    output.lines().filter_map(parse_list_line).collect()
}

fn parse_list_line(line: &str) -> Option<MountedVolume> {
    let (slot, rest) = line.trim().split_once(": ")?;
    let slot: u32 = slot.trim().parse().ok()?;

    let mapper = format!(" /dev/mapper/veracrypt{slot}");
    let dev_start = rest
        .rmatch_indices(&mapper)
        .map(|(start, _)| start)
        .find(|start| {
            matches!(
                rest[start + mapper.len()..].chars().next(),
                None | Some(' ')
            )
        })
        .or_else(|| rest.rfind(" /dev/"))?;
    let volume = &rest[..dev_start];
    let after_volume = &rest[dev_start + 1..];
    let (device, mount_point) = match after_volume.split_once(' ') {
        Some((d, m)) => (d, m.trim()),
        None => (after_volume, ""),
    };

    let mount_point = match mount_point {
        "" | "-" => None,
        m => Some(PathBuf::from(m)),
    };
    Some(MountedVolume {
        slot,
        volume: PathBuf::from(volume),
        virtual_device: PathBuf::from(device),
        mount_point,
    })
}

/// Where to look for pkexec. Never taken from PATH, since it decides what
/// runs as root.
const TRUSTED_PKEXEC: &[&str] = &["/usr/bin/pkexec", "/bin/pkexec"];

/// The system's pkexec, from a fixed location.
pub(crate) fn trusted_pkexec() -> Result<&'static Path> {
    TRUSTED_PKEXEC
        .iter()
        .map(Path::new)
        .find(|p| is_executable(p))
        .ok_or_else(|| Error::NotInstalled("pkexec (polkit)".into()))
}

/// Longest error message passed on to the user, in characters.
const MAX_ERROR_CHARS: usize = 600;

/// Turn a failed command's output into a short message for the user.
fn error_message(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let text = text.trim();
    let text = text.strip_prefix("Error: ").unwrap_or(text);
    if text.is_empty() {
        format!("veracrypt exited with {}", output.status)
    } else {
        truncate(text, MAX_ERROR_CHARS)
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

/// The only folders a binary may be in to run as root on Linux.
///
/// Ownership alone proves nothing: a user can mount a FUSE filesystem on any
/// folder of their own, and it may claim that its files belong to root. They
/// can't mount one on these folders.
#[cfg(unix)]
const TRUSTED_DIRS: &[&str] = &[
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/bin",
    "/sbin",
];

/// Refuse to run a binary as root unless only root could have put it there.
/// `binary` must be a canonical path.
#[cfg(unix)]
fn ensure_trusted(binary: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;

    let trusted = |p: &Path| {
        p.metadata()
            .map(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
            .unwrap_or(false)
    };
    let ok = if cfg!(target_os = "linux") {
        in_trusted_dir(binary) && binary.ancestors().all(trusted)
    } else {
        // macOS keeps VeraCrypt in /Applications, which admins can write to.
        binary.ancestors().take(2).all(trusted)
    };
    if ok {
        Ok(())
    } else {
        Err(Error::UntrustedBinary(binary.to_path_buf()))
    }
}

/// Whether `binary` is directly in one of [`TRUSTED_DIRS`].
#[cfg(unix)]
fn in_trusted_dir(binary: &Path) -> bool {
    binary
        .parent()
        .is_some_and(|dir| TRUSTED_DIRS.iter().any(|t| dir == Path::new(t)))
}

#[cfg(not(unix))]
fn ensure_trusted(_binary: &Path) -> Result<()> {
    Ok(())
}

/// Locate an executable on PATH (or accept an explicit path).
fn find_executable(name: &OsStr) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 {
        return is_executable(candidate).then(|| candidate.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(unix)]
fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
fn is_root() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use secrecy::SecretString;

    #[test]
    fn parses_list_output() {
        let out = "1: /home/me/vault.hc /dev/mapper/veracrypt1 /media/veracrypt1\n\
                   2: /dev/sdb1 /dev/mapper/veracrypt2 /mnt/usb\n";
        let vols = parse_list(out);
        assert_eq!(vols.len(), 2);
        assert_eq!(vols[0].slot, 1);
        assert_eq!(vols[0].volume, PathBuf::from("/home/me/vault.hc"));
        assert_eq!(
            vols[0].virtual_device,
            PathBuf::from("/dev/mapper/veracrypt1")
        );
        assert_eq!(
            vols[0].mount_point,
            Some(PathBuf::from("/media/veracrypt1"))
        );
        assert_eq!(vols[1].volume, PathBuf::from("/dev/sdb1"));
    }

    #[test]
    fn parses_paths_with_spaces() {
        let vols =
            parse_list("3: /home/me/My Files/v 1.hc /dev/mapper/veracrypt3 /media/my vault\n");
        assert_eq!(vols[0].volume, PathBuf::from("/home/me/My Files/v 1.hc"));
        assert_eq!(vols[0].mount_point, Some(PathBuf::from("/media/my vault")));
    }

    #[test]
    fn parses_paths_that_contain_a_device_name() {
        let parse = |line: &str| {
            let v = parse_list(line).remove(0);
            (v.volume, v.virtual_device, v.mount_point.unwrap())
        };
        let expect = |v: &str, d: &str, m: &str| (v.into(), d.into(), m.into());

        // In the volume, also with the name of another slot.
        assert_eq!(
            parse("1: /me/a /dev/b.hc /dev/mapper/veracrypt1 /media/veracrypt1"),
            expect(
                "/me/a /dev/b.hc",
                "/dev/mapper/veracrypt1",
                "/media/veracrypt1"
            )
        );
        assert_eq!(
            parse("1: /me/a /dev/mapper/veracrypt12 /b.hc /dev/mapper/veracrypt1 /mnt"),
            expect(
                "/me/a /dev/mapper/veracrypt12 /b.hc",
                "/dev/mapper/veracrypt1",
                "/mnt"
            )
        );
        assert_eq!(
            parse("1: /me/a /dev/mapper/veracrypt1 /etc.hc /dev/mapper/veracrypt1 /mnt"),
            expect(
                "/me/a /dev/mapper/veracrypt1 /etc.hc",
                "/dev/mapper/veracrypt1",
                "/mnt"
            )
        );
        // In the mount point.
        assert_eq!(
            parse("2: /me/a.hc /dev/mapper/veracrypt2 /mnt/x /dev/y"),
            expect("/me/a.hc", "/dev/mapper/veracrypt2", "/mnt/x /dev/y")
        );
        // Other device names, as on macOS.
        assert_eq!(
            parse("1: /me/a /dev/b.hc /dev/disk4 /Volumes/NO NAME"),
            expect("/me/a /dev/b.hc", "/dev/disk4", "/Volumes/NO NAME")
        );
    }

    #[test]
    fn parses_volume_without_mount_point() {
        let vols = parse_list(
            "1: /home/me/v.hc /dev/mapper/veracrypt1 -\n4: /x.hc /dev/mapper/veracrypt4\n",
        );
        assert_eq!(vols[0].mount_point, None);
        assert_eq!(vols[1].mount_point, None);
    }

    #[test]
    fn classifies_common_errors() {
        let c = |m: &str| crate::error::classify(m.to_owned());
        assert!(matches!(
            c("Incorrect password or not a VeraCrypt volume."),
            Error::WrongPassword
        ));
        assert!(matches!(
            c("Incorrect keyfile(s) and/or password or not a VeraCrypt volume."),
            Error::WrongPassword
        ));
        assert!(matches!(
            c("The volume you are trying to mount is already mounted."),
            Error::AlreadyMounted
        ));
        assert!(matches!(
            c("umount: /media/veracrypt1: target is busy."),
            Error::VolumeBusy
        ));
        assert!(matches!(c("Something else"), Error::CommandFailed(_)));
    }

    #[test]
    fn truncates_long_errors_on_char_boundaries() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("ééééé", 3), "ééé…");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_untrusted_binaries() {
        // Either not owned by root, or in a world-writable folder (/tmp).
        let path = std::env::temp_dir().join(format!("cryptdeck-test-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        let result = ensure_trusted(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(result, Err(Error::UntrustedBinary(_))));
    }

    #[cfg(unix)]
    #[test]
    fn accepts_system_binaries() {
        let sh = Path::new("/bin/sh").canonicalize().unwrap();
        ensure_trusted(&sh).unwrap();
    }

    // Root-owned all the way up, but not in a program folder.
    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_root_owned_files_elsewhere() {
        let path = Path::new("/etc/passwd").canonicalize().unwrap();
        assert!(matches!(
            ensure_trusted(&path),
            Err(Error::UntrustedBinary(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn trusts_only_the_system_program_folders() {
        for ok in ["/usr/bin/veracrypt", "/usr/local/bin/veracrypt"] {
            assert!(in_trusted_dir(Path::new(ok)), "{ok}");
        }
        for bad in [
            "/run/user/1000/veracrypt",
            "/home/me/usr/bin/veracrypt",
            "/usr/bin/sub/veracrypt",
            "/usr/binary/veracrypt",
            "/opt/veracrypt",
            "/",
        ] {
            assert!(!in_trusted_dir(Path::new(bad)), "{bad}");
        }
    }

    #[test]
    fn locks_unattended_only_without_a_password_dialog() {
        let cli = VeraCryptCli::new();
        assert!(!cli
            .clone()
            .with_elevation(Elevation::Pkexec)
            .can_lock_unattended());
        assert!(cli.with_elevation(Elevation::None).can_lock_unattended());
    }

    #[test]
    fn ignores_junk_lines() {
        assert!(parse_list("No volumes mounted.\n\n").is_empty());
    }

    // Uses Unix paths; the veracrypt CLI backend targets Linux and macOS.
    #[test]
    #[cfg(unix)]
    fn mount_args_never_contain_password() {
        let req = MountRequest {
            volume: "/vols/a.hc".into(),
            mount_point: Some("/mnt/a".into()),
            password: SecretString::from("hunter2"),
            pim: Some(500),
            keyfiles: vec!["/k/one".into(), "/k/two".into()],
            read_only: true,
            hidden: false,
        };
        let a: Vec<String> = mount_args(&req)
            .unwrap()
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect();
        assert!(!a.iter().any(|s| s.contains("hunter2")));
        assert!(a.contains(&"--stdin".to_string()));
        assert!(a.contains(&"--pim=500".to_string()));
        assert!(a.contains(&"/k/one,/k/two".to_string()));
        assert!(a.contains(&"--mount-options=ro".to_string()));
        assert_eq!(
            a.contains(&"--fs-options=nosuid,nodev".to_string()),
            cfg!(target_os = "linux")
        );
        assert_eq!(&a[a.len() - 2..], ["/vols/a.hc", "/mnt/a"]);
    }

    #[test]
    #[cfg(unix)]
    fn mount_args_defaults_avoid_prompts() {
        let req = MountRequest {
            volume: "/vols/a.hc".into(),
            mount_point: None,
            password: SecretString::from("pw"),
            pim: None,
            keyfiles: vec![],
            read_only: false,
            hidden: false,
        };
        let a = mount_args(&req).unwrap();
        assert!(a.contains(&OsString::from("--pim=0")));
        let k = a.iter().position(|s| s == "--keyfiles").unwrap();
        assert_eq!(a[k + 1], "");
        assert_eq!(
            a.contains(&OsString::from("--fs-options=nosuid,nodev")),
            cfg!(target_os = "linux")
        );
        assert_eq!(a.last().unwrap(), "/vols/a.hc");
    }
}
