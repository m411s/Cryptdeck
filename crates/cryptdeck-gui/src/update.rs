//! Updates from the GitHub releases.
//!
//! Cryptdeck asks GitHub for the latest release now and then (if the user
//! left "Check for updates" on) and offers it when it's newer. Where the
//! running copy is a single file the user owns — the AppImage, the binary
//! from the Linux tarball, or `cryptdeck.exe` from the Windows zip — it can
//! install the update itself: it downloads the package for this system,
//! checks it against `SHA256SUMS.txt` from the same release, which one of
//! our release keys must have signed (see `signature.rs`), moves the running
//! file aside to `.old` (Linux and Windows both allow that) and puts the new
//! one in its place. The next start removes the `.old` file.
//!
//! Everything else (the .deb, the macOS app) only gets a link to the release
//! page. Inside a Flatpak there's no check at all: Flatpak updates the app.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const REPOSITORY: &str = "m411s/Cryptdeck";
const CHECKSUMS: &str = "SHA256SUMS.txt";
const SIGNATURE: &str = "SHA256SUMS.txt.sig";
pub const LOG_FILE: &str = "update.log";
pub const OLD_LOG_FILE: &str = "update.log.old";
/// Past this size the log moves to `update.log.old` and starts over.
const LOG_LIMIT: u64 = 256 * 1024;
pub const RELEASES_PAGE: &str = "https://github.com/m411s/Cryptdeck/releases/latest";

/// The version of this build, from Cargo.toml.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Which download replaces this installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    /// `Cryptdeck-<v>-x86_64.AppImage`
    AppImage,
    /// `cryptdeck-<v>-linux-x86_64.tar.gz`, with the binary `cryptdeck` inside.
    LinuxTar,
    /// `Cryptdeck-<v>-windows-x86_64.zip`, with `cryptdeck.exe` inside.
    WindowsZip,
}

impl Package {
    fn asset_name(self, version: &str) -> String {
        match self {
            Package::AppImage => format!("Cryptdeck-{version}-x86_64.AppImage"),
            Package::LinuxTar => format!("cryptdeck-{version}-linux-x86_64.tar.gz"),
            Package::WindowsZip => format!("Cryptdeck-{version}-windows-x86_64.zip"),
        }
    }
}

/// A release newer than this build.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    /// The package for this installation and the checksums, when there's a
    /// package Cryptdeck can install itself.
    install: Option<Install>,
}

#[derive(Debug, Clone)]
struct Install {
    package: Package,
    name: String,
    url: String,
    checksums_url: String,
    /// `None` when the release isn't signed; installing it then fails with a
    /// message that says so.
    signature_url: Option<String>,
}

impl Release {
    /// Whether "Update now" can install this release, or only the release
    /// page can help.
    pub fn installable(&self) -> bool {
        self.install.is_some()
    }
}

/// Whether to look for updates at all. Flatpak installs are updated by
/// Flatpak (or the software centre).
pub fn supported() -> bool {
    !Path::new("/.flatpak-info").exists()
}

/// The file to replace and how, or `None` when this copy can't update
/// itself (a .deb under /usr, macOS, `cargo run`, another architecture).
fn current_install() -> Option<(Package, PathBuf)> {
    if cfg!(debug_assertions) || !cfg!(target_arch = "x86_64") {
        return None;
    }
    if cfg!(target_os = "linux") {
        if let Some(appimage) = crate::appimage::current() {
            return Some((Package::AppImage, appimage));
        }
        let exe = std::env::current_exe().ok()?;
        // Installed by a package manager: leave it to the package manager.
        if exe.starts_with("/usr") || exe.starts_with("/opt") || exe.starts_with("/app") {
            return None;
        }
        return Some((Package::LinuxTar, exe));
    }
    if cfg!(windows) {
        return Some((Package::WindowsZip, std::env::current_exe().ok()?));
    }
    None
}

fn agent() -> ureq::Agent {
    // ring rather than aws-lc-rs: no C toolchain or CMake needed, and its
    // licenses pass deny.toml. rustls deprecated it only because ring lacks
    // post-quantum key exchange, which a version check doesn't need.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        // Also applies to every redirect.
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(format!("Cryptdeck/{CURRENT}"))
        .build()
        .new_agent()
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

/// The latest release if it's newer than this build, else `None`.
/// Blocking: run it off the UI thread.
pub fn find_newer() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let response = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call();
    let body = match response {
        Ok(mut r) => r
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(|e| e.to_string())?,
        // No release published yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let release: ApiRelease = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(newer_release(
        release,
        CURRENT,
        current_install().map(|(p, _)| p),
    ))
}

fn newer_release(release: ApiRelease, current: &str, package: Option<Package>) -> Option<Release> {
    if release.draft || release.prerelease {
        return None;
    }
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    if !is_newer(&version, current) {
        return None;
    }
    let asset = |name: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name == name && a.browser_download_url.starts_with("https://"))
            .map(|a| a.browser_download_url.clone())
    };
    let install = package.and_then(|package| {
        let name = package.asset_name(&version);
        Some(Install {
            url: asset(&name)?,
            checksums_url: asset(CHECKSUMS)?,
            signature_url: asset(SIGNATURE),
            package,
            name,
        })
    });
    Some(Release { version, install })
}

/// `1.2.3` as numbers. Pre-releases (`1.2.3-rc.1`) and anything else don't parse.
fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = v.split('.').map(|p| p.parse::<u64>().ok());
    let version = (
        parts.next()??,
        parts.next()??,
        parts.next().unwrap_or(Some(0))?,
    );
    parts.next().is_none().then_some(version)
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Download, verify and install `release` over the running copy. Returns
/// the program to start in place of this one. Blocking. If anything fails,
/// the running copy is left as it was.
pub fn install(release: &Release) -> Result<PathBuf, String> {
    let (package, target) = current_install().ok_or("this copy can't update itself")?;
    install_to(release, package, &target)?;
    log(&format!(
        "installed {} over {}",
        release.version,
        target.display()
    ));
    Ok(target)
}

fn install_to(release: &Release, package: Package, target: &Path) -> Result<(), String> {
    let install = release
        .install
        .as_ref()
        .filter(|i| i.package == package)
        .ok_or("no package for this system")?;
    let agent = agent();

    let signature_url = install
        .signature_url
        .as_ref()
        .ok_or_else(|| rust_i18n::t!("update.unsigned").to_string())?;
    let checksums = fetch_text(&agent, &install.checksums_url)?;
    let signature = fetch_text(&agent, signature_url)?;
    if !crate::signature::is_from_us(checksums.as_bytes(), &signature) {
        return Err(rust_i18n::t!("update.bad_signature").to_string());
    }
    // The file names contain the version, so an old release can't pass as a
    // new one.
    let expected = find_hash(&checksums, &install.name)
        .ok_or_else(|| format!("{CHECKSUMS} has no entry for {}", install.name))?;

    let download = sibling(target, ".download");
    let ready = sibling(target, ".new");
    let result = (|| {
        let actual = fetch_to(&agent, &install.url, &download)?;
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(rust_i18n::t!("update.checksum_mismatch").to_string());
        }
        match package {
            Package::AppImage => fs::rename(&download, &ready).map_err(|e| e.to_string())?,
            Package::LinuxTar => extract_tar(&download, &ready)?,
            Package::WindowsZip => extract_zip(&download, &ready)?,
        }
        make_executable(&ready).map_err(|e| e.to_string())?;
        replace(target, &ready).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_file(&download);
    let _ = fs::remove_file(&ready);
    result
}

/// A small text file from the release.
fn fetch_text(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(1 << 20)
        .read_to_string()
        .map_err(|e| e.to_string())
}

/// Download `url` into `path` and return its SHA-256 in hex.
fn fetch_to(agent: &ureq::Agent, url: &str, path: &Path) -> Result<String, String> {
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    let mut body = response.body_mut().with_config().limit(512 << 20).reader();
    let mut file = fs::File::create(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = body.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hash for `name` in `sha256sum` output.
fn find_hash(checksums: &str, name: &str) -> Option<String> {
    checksums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hash.to_string())
    })
}

/// `path` with `suffix` appended to its file name.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Move the running file aside and the new one into its place. If the
/// second step fails, put the old one back.
fn replace(target: &Path, replacement: &Path) -> io::Result<()> {
    let old = sibling(target, ".old");
    let _ = fs::remove_file(&old);
    fs::rename(target, &old)?;
    if let Err(e) = fs::rename(replacement, target) {
        let _ = fs::rename(&old, target);
        return Err(e);
    }
    Ok(())
}

/// Where update problems are written down: `update.log` in the config
/// folder. The window only shows an error until it's dismissed; the log
/// keeps it.
pub fn log_path() -> Option<PathBuf> {
    crate::store::config_dir().map(|d| d.join(LOG_FILE))
}

/// Append a line to the update log, with the time (UTC) and this version.
/// Problems writing it are ignored: the log is a help, not a requirement.
pub fn log(message: &str) {
    if let Some(path) = log_path() {
        let _ = append_log(&path, message);
    }
}

fn append_log(path: &Path, message: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        crate::store::create_private_dir(dir)?;
    }
    if fs::metadata(path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        fs::rename(path, path.with_file_name(OLD_LOG_FILE))?;
    }
    let mut file = crate::store::open_private(path, fs::OpenOptions::new().append(true))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // One entry per line, even if the message has line breaks.
    let message = message.replace(['\r', '\n'], " ");
    writeln!(file, "{} {CURRENT} {message}", utc_timestamp(now))
}

/// `2026-12-12T16:14:20Z` for seconds since 1970.
fn utc_timestamp(secs: u64) -> String {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// On start: remove what an update left next to the program.
pub fn delete_leftovers() {
    if let Some((_, target)) = current_install() {
        for suffix in [".old", ".new", ".download"] {
            let _ = fs::remove_file(sibling(&target, suffix));
        }
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn extract_tar(archive: &Path, out: &Path) -> Result<(), String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in tar.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let is_binary = entry.header().entry_type().is_file()
            && entry
                .path()
                .ok()
                .is_some_and(|p| p.file_name() == Some("cryptdeck".as_ref()));
        if is_binary {
            let mut file = fs::File::create(out).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
            return file.sync_all().map_err(|e| e.to_string());
        }
    }
    Err("the download has no cryptdeck program in it".into())
}

#[cfg(not(target_os = "linux"))]
fn extract_tar(_archive: &Path, _out: &Path) -> Result<(), String> {
    Err("not supported on this system".into())
}

#[cfg(windows)]
fn extract_zip(archive: &Path, out: &Path) -> Result<(), String> {
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let is_binary = entry.is_file()
            && entry
                .enclosed_name()
                .is_some_and(|p| p.file_name() == Some("cryptdeck.exe".as_ref()));
        if is_binary {
            let mut file = fs::File::create(out).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
            return file.sync_all().map_err(|e| e.to_string());
        }
    }
    Err("the download has no cryptdeck.exe in it".into())
}

#[cfg(not(windows))]
fn extract_zip(_archive: &Path, _out: &Path) -> Result<(), String> {
    Err("not supported on this system".into())
}

/// Start the updated program. The caller then quits.
pub fn relaunch(program: &Path, background: bool) -> io::Result<()> {
    let mut command = std::process::Command::new(program);
    if background {
        command.arg(crate::autostart::BACKGROUND_FLAG);
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[&str]) -> ApiRelease {
        ApiRelease {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            assets: assets
                .iter()
                .map(|n| ApiAsset {
                    name: n.to_string(),
                    browser_download_url: format!("https://example.invalid/{n}"),
                })
                .collect(),
        }
    }

    #[test]
    fn log_appends_one_line_per_entry_and_rotates() {
        let dir = std::env::temp_dir().join(format!("cryptdeck-log-{}", std::process::id()));
        let path = dir.join(LOG_FILE);
        append_log(&path, "first").unwrap();
        append_log(&path, "second\nwith a break").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with(&format!(" {CURRENT} first")));
        assert!(lines[1].ends_with("second with a break"));

        fs::write(&path, vec![b'x'; LOG_LIMIT as usize + 1]).unwrap();
        append_log(&path, "after rotating").unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .ends_with("after rotating\n"));
        assert!(sibling(&path, ".old").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&dir), mode(&path)), (0o700, 0o600));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_plain_http() {
        let result = agent().get("http://127.0.0.1:9/").call();
        assert!(matches!(result, Err(ureq::Error::RequireHttpsOnly(_))));
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_timestamp(1_797_092_060), "2026-12-12T16:14:20Z");
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
        assert!(!is_newer("0.3.0-rc.1", "0.2.0"));
        assert!(!is_newer("nonsense", "0.2.0"));
    }

    #[test]
    fn finds_the_package_for_this_install() {
        let r = release(
            "v0.3.0",
            &["Cryptdeck-0.3.0-x86_64.AppImage", "SHA256SUMS.txt"],
        );
        let found = newer_release(r, "0.2.0", Some(Package::AppImage)).unwrap();
        assert_eq!(found.version, "0.3.0");
        assert!(found.installable());
    }

    #[test]
    fn refuses_an_unsigned_release_before_downloading() {
        let name = "Cryptdeck-0.3.0-x86_64.AppImage";
        let newer = |assets: &[&str]| {
            newer_release(release("v0.3.0", assets), "0.2.0", Some(Package::AppImage)).unwrap()
        };
        let signed = newer(&[name, CHECKSUMS, SIGNATURE]).install.unwrap();
        assert!(signed.signature_url.unwrap().ends_with(SIGNATURE));

        let error = install_to(
            &newer(&[name, CHECKSUMS]),
            Package::AppImage,
            Path::new("/nonexistent/cryptdeck"),
        );
        assert_eq!(error, Err(rust_i18n::t!("update.unsigned").to_string()));
    }

    #[test]
    fn without_checksums_or_package_only_the_page_helps() {
        let r = release("v0.3.0", &["Cryptdeck-0.3.0-x86_64.AppImage"]);
        assert!(!newer_release(r, "0.2.0", Some(Package::AppImage))
            .unwrap()
            .installable());
        let r = release("v0.3.0", &["SHA256SUMS.txt"]);
        assert!(!newer_release(r, "0.2.0", Some(Package::LinuxTar))
            .unwrap()
            .installable());
        let r = release("v0.3.0", &[]);
        assert!(!newer_release(r, "0.2.0", None).unwrap().installable());
    }

    #[test]
    fn ignores_old_and_pre_releases() {
        assert!(newer_release(release("v0.2.0", &[]), "0.2.0", None).is_none());
        let mut pre = release("v0.3.0", &[]);
        pre.prerelease = true;
        assert!(newer_release(pre, "0.2.0", None).is_none());
    }

    #[test]
    fn reads_sha256sum_output() {
        let hash = "a".repeat(64);
        let sums = format!(
            "{hash}  Cryptdeck-0.3.0-x86_64.AppImage\n{}  *cryptdeck-0.3.0-linux-x86_64.tar.gz\n",
            "b".repeat(64)
        );
        assert_eq!(
            find_hash(&sums, "Cryptdeck-0.3.0-x86_64.AppImage"),
            Some(hash)
        );
        assert_eq!(
            find_hash(&sums, "cryptdeck-0.3.0-linux-x86_64.tar.gz"),
            Some("b".repeat(64))
        );
        assert_eq!(find_hash(&sums, "other"), None);
    }

    #[test]
    fn replaces_and_keeps_the_old_file() {
        let dir = std::env::temp_dir().join(format!("cryptdeck-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Cryptdeck.AppImage");
        let new = dir.join("Cryptdeck.AppImage.new");
        fs::write(&target, "old").unwrap();
        fs::write(&new, "new").unwrap();
        replace(&target, &new).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(
            fs::read_to_string(dir.join("Cryptdeck.AppImage.old")).unwrap(),
            "old"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

/// Talks to GitHub: `cargo test -p cryptdeck -- --ignored github`.
#[cfg(test)]
mod network_tests {
    use super::*;

    #[test]
    #[ignore = "needs network access"]
    fn github_latest_release_parses() {
        let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
        let body = agent()
            .get(&url)
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        let release: ApiRelease = serde_json::from_str(&body).unwrap();
        let found = newer_release(release, "0.0.1", Some(Package::AppImage)).unwrap();
        assert!(
            found.installable(),
            "no AppImage and checksums in {found:?}"
        );
        assert!(find_newer().is_ok());
    }

    /// Downloads the latest tarball, checks it and swaps it in for a dummy.
    #[test]
    #[ignore = "needs network access"]
    fn github_install_replaces_a_file() {
        let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
        let body = agent()
            .get(&url)
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        let release: ApiRelease = serde_json::from_str(&body).unwrap();
        let release = newer_release(release, "0.0.1", Some(Package::LinuxTar)).unwrap();
        let dir = std::env::temp_dir().join(format!("cryptdeck-install-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("cryptdeck");
        fs::write(&target, "old").unwrap();
        install_to(&release, Package::LinuxTar, &target).unwrap();
        let new = fs::read(&target).unwrap();
        assert!(new.starts_with(b"\x7fELF"), "not a Linux binary");
        assert_eq!(fs::read(sibling(&target, ".old")).unwrap(), b"old");
        assert!(!sibling(&target, ".download").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
