//! Checks the signature of a release's `SHA256SUMS.txt`.
//!
//! The maintainer signs that file with `ssh-keygen -Y sign`, using an Ed25519
//! key that never leaves their hands: GitHub doesn't have it, so access to
//! the repository isn't enough to ship an update. The public keys are built
//! into Cryptdeck from `packaging/release-signers`, which `ssh-keygen -Y
//! verify` reads too. There are two, so that a lost key doesn't cut off the
//! installed copies.
//!
//! The format is described in OpenSSH's PROTOCOL.sshsig.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ring::signature::{UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256, Sha512};

/// One line per key: `release@cryptdeck namespaces="…" ssh-ed25519 AAAA…`.
const SIGNERS: &str = include_str!("../../../packaging/release-signers");
/// Keeps signatures made for other purposes from counting here.
const NAMESPACE: &[u8] = b"cryptdeck-release";
const KEY_TYPE: &[u8] = b"ssh-ed25519";
const MAGIC: &[u8] = b"SSHSIG";

/// Whether `signature` (the content of `SHA256SUMS.txt.sig`) is one of our
/// release keys' signature of `message`.
pub fn is_from_us(message: &[u8], signature: &str) -> bool {
    verify(message, signature, &keys(SIGNERS)).is_some()
}

/// The raw public keys in an allowed-signers file.
fn keys(signers: &str) -> Vec<[u8; 32]> {
    signers
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            words.find(|w| w.as_bytes() == KEY_TYPE)?;
            public_key(&STANDARD.decode(words.next()?).ok()?)
        })
        .collect()
}

fn verify(message: &[u8], armored: &str, trusted: &[[u8; 32]]) -> Option<()> {
    let base64: String = armored
        .trim()
        .strip_prefix("-----BEGIN SSH SIGNATURE-----")?
        .strip_suffix("-----END SSH SIGNATURE-----")?
        .split_whitespace()
        .collect();
    let blob = STANDARD.decode(base64).ok()?;

    let mut rest = blob.strip_prefix(MAGIC)?.strip_prefix(&[0, 0, 0, 1])?;
    let key = public_key(string(&mut rest)?)?;
    let namespace = string(&mut rest)?;
    let reserved = string(&mut rest)?;
    let hash_name = string(&mut rest)?;
    let mut signature = string(&mut rest)?;
    if !rest.is_empty() || namespace != NAMESPACE || !trusted.contains(&key) {
        return None;
    }
    if string(&mut signature)? != KEY_TYPE {
        return None;
    }
    let raw = string(&mut signature)?;
    if !signature.is_empty() {
        return None;
    }

    let hash = match hash_name {
        b"sha512" => Sha512::digest(message).to_vec(),
        b"sha256" => Sha256::digest(message).to_vec(),
        _ => return None,
    };
    let mut signed = MAGIC.to_vec();
    for part in [namespace, reserved, hash_name, &hash] {
        signed.extend((part.len() as u32).to_be_bytes());
        signed.extend(part);
    }
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&signed, raw)
        .ok()
}

/// The 32 bytes in an SSH public key blob, if it's Ed25519.
fn public_key(mut blob: &[u8]) -> Option<[u8; 32]> {
    if string(&mut blob)? != KEY_TYPE {
        return None;
    }
    let key = string(&mut blob)?.try_into().ok()?;
    blob.is_empty().then_some(key)
}

/// Take one SSH string (length, then bytes) off the front of `data`.
fn string<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (len, rest) = data.split_first_chunk::<4>()?;
    let (value, rest) = rest.split_at_checked(u32::from_be_bytes(*len) as usize)?;
    *data = rest;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made with `ssh-keygen -Y sign` and throwaway keys that no longer exist.
    const MESSAGE: &[u8] = include_bytes!("../tests/signature/SHA256SUMS.txt");
    const TEST_SIGNERS: &str = include_str!("../tests/signature/signers");
    const BY_MAIN: &str = include_str!("../tests/signature/main.sig");
    const BY_SPARE: &str = include_str!("../tests/signature/spare.sig");
    const BY_STRANGER: &str = include_str!("../tests/signature/stranger.sig");
    const OTHER_NAMESPACE: &str = include_str!("../tests/signature/other-namespace.sig");

    fn accepts(message: &[u8], signature: &str) -> bool {
        verify(message, signature, &keys(TEST_SIGNERS)).is_some()
    }

    #[test]
    fn accepts_both_keys() {
        assert_eq!(keys(TEST_SIGNERS).len(), 2);
        assert!(accepts(MESSAGE, BY_MAIN));
        assert!(accepts(MESSAGE, BY_SPARE));
        // Windows line endings in the signature don't matter.
        assert!(accepts(MESSAGE, &BY_MAIN.replace('\n', "\r\n")));
    }

    #[test]
    fn refuses_everything_else() {
        assert!(!accepts(MESSAGE, BY_STRANGER));
        assert!(!accepts(MESSAGE, OTHER_NAMESPACE));
        assert!(!accepts(b"changed", BY_MAIN));
        assert!(!accepts(MESSAGE, ""));
        assert!(!accepts(MESSAGE, "Not Found"));
        assert!(verify(MESSAGE, BY_MAIN, &[]).is_none());
        // The test keys don't count for real updates.
        assert!(!is_from_us(MESSAGE, BY_MAIN));
    }

    #[test]
    fn refuses_damaged_signatures_without_panicking() {
        let body: String = BY_MAIN.lines().filter(|l| !l.starts_with("--")).collect();
        let blob = STANDARD.decode(body).unwrap();
        let armor = |b: &[u8]| {
            format!(
                "-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n",
                STANDARD.encode(b)
            )
        };
        assert!(accepts(MESSAGE, &armor(&blob)));
        for i in 0..blob.len() {
            assert!(!accepts(MESSAGE, &armor(&blob[..i])), "cut at {i}");
            let mut changed = blob.clone();
            changed[i] ^= 1;
            assert!(!accepts(MESSAGE, &armor(&changed)), "changed at {i}");
        }
        let mut longer = blob.clone();
        longer.push(0);
        assert!(!accepts(MESSAGE, &armor(&longer)));
    }

    /// Without them, no copy of this version could update itself.
    #[test]
    fn has_a_main_and_a_spare_key() {
        let keys = keys(SIGNERS);
        assert_eq!(keys.len(), 2, "run packaging/new-signing-keys.sh");
        assert_ne!(keys[0], keys[1]);
    }
}
