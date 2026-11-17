//! Updates: a signed manifest on the release pages of GitHub and got.az names the newest
//! version and the SHA-256 of its executable. The manifest counts only if its ECDSA P-256
//! signature checks out against the key built into Goby, so neither host, nor anyone who
//! takes one over, can hand out a different program. Both hosts are asked and the newest
//! verified version wins, so one of them going down or falling behind changes nothing.

use windows::Win32::Foundation::STATUS_SUCCESS;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_ECCKEY_BLOB, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM,
    BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    BCRYPT_SHA256_ALG_HANDLE, BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptHash, BCryptImportKeyPair,
    BCryptOpenAlgorithmProvider, BCryptVerifySignature,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::files::{self, File};
use crate::manifest::{MAX_MANIFEST, current, parse};
pub use crate::manifest::{Manifest, show};
use std::time::{Duration, Instant};

/// The public half of the release key, X then Y. The private half is kept encrypted with
/// the author's other secrets and signs every release's manifest.
const PUBLIC_KEY: [u8; 64] = [
    0xa0, 0xf9, 0x7d, 0xff, 0xfd, 0x39, 0x3a, 0x5c, 0x76, 0x8c, 0xc4, 0x52, 0xa9, 0x0b, 0x7c, 0x1b, 0x03, 0x12, 0x8c,
    0x01, 0x75, 0x54, 0x9e, 0xff, 0x34, 0x65, 0xbb, 0xab, 0x9b, 0x72, 0x9e, 0x7a, 0x4c, 0xfa, 0x57, 0x05, 0x28, 0xd6,
    0x06, 0x94, 0xcc, 0x55, 0x2c, 0xb6, 0x1c, 0xb0, 0xef, 0xdc, 0x2b, 0x6d, 0x1a, 0x68, 0xe0, 0x17, 0x69, 0x50, 0x4f,
    0x6e, 0x01, 0xce, 0x62, 0xd6, 0x76, 0xd6,
];

/// Where each host keeps the manifest of its latest release, and its signature next to it.
const SOURCES: [&str; 2] = [
    "https://github.com/Sadykhzadeh/goby/releases/latest/download/goby-update",
    "https://got.az/azer/goby/releases/download/latest/goby-update",
];

/// Whole-request limits. Each socket wait is bounded on its own too, but a peer that sends a
/// byte every few seconds never trips those, so a download needs a limit on the whole.
const FETCH_WITHIN: Duration = Duration::from_secs(60);
const DOWNLOAD_WITHIN: Duration = Duration::from_secs(600);

/// `None` when Windows could not hash, so that nothing is ever compared with a hash that
/// was not computed.
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let hashed = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    (hashed == STATUS_SUCCESS).then_some(out)
}

/// Whether `signature` (r then s, 32 bytes each) signs `message` under `key` (X then Y).
fn verify_with(key: &[u8; 64], message: &[u8], signature: &[u8]) -> bool {
    if signature.len() != 64 {
        return false;
    }
    let header = BCRYPT_ECCKEY_BLOB { dwMagic: BCRYPT_ECDSA_PUBLIC_P256_MAGIC, cbKey: 32 };
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend(header.dwMagic.to_le_bytes());
    blob.extend(header.cbKey.to_le_bytes());
    blob.extend(key);
    let Some(hash) = sha256(message) else { return false };
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        let opened = BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_ECDSA_P256_ALGORITHM,
            PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        );
        if opened != STATUS_SUCCESS {
            return false;
        }
        let mut handle = BCRYPT_KEY_HANDLE::default();
        let ok = BCryptImportKeyPair(alg, None, BCRYPT_ECCPUBLIC_BLOB, &mut handle, &blob, 0) == STATUS_SUCCESS
            && BCryptVerifySignature(handle, None, &hash, signature, BCRYPT_FLAGS(0)) == STATUS_SUCCESS;
        if !handle.is_invalid() {
            let _ = BCryptDestroyKey(handle);
        }
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        ok
    }
}

pub fn verify(message: &[u8], signature: &[u8]) -> bool {
    verify_with(&PUBLIC_KEY, message, signature)
}

/// Collects a body that `read` fills in chunks, returning how many bytes each read gave and
/// zero at the end. Refused past `max` bytes, or once `deadline` has passed with the body
/// still going. A read blocks for at most the session's receive timeout, so the body ends
/// within that long after the deadline.
fn read_body(max: u64, deadline: Instant, mut read: impl FnMut(&mut [u8]) -> Option<usize>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match read(&mut buf)? {
            0 => return Some(out),
            n => out.extend_from_slice(&buf[..n]),
        }
        if out.len() as u64 > max || Instant::now() > deadline {
            return None;
        }
    }
}

/// GET over HTTPS through WinHTTP, which checks the certificate against Windows' store and
/// follows redirects only to HTTPS. `None` for anything but a 200 within `max` bytes, with
/// the body read before `deadline`. The deadline is checked between reads; connecting and
/// the headers are bounded by the session's socket timeouts.
pub fn get(url: &str, max: u64, deadline: Instant) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let agent = HSTRING::from(format!("Goby/{}", env!("CARGO_PKG_VERSION")));
    unsafe {
        let session = WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 10_000, 20_000);
        let body = (|| {
            let connect = WinHttpConnect(session, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0);
            if connect.is_null() {
                return None;
            }
            let request = WinHttpOpenRequest(
                connect,
                w!("GET"),
                &HSTRING::from(path.as_str()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            );
            let read = (|| {
                if request.is_null() {
                    return None;
                }
                WinHttpSendRequest(request, None, None, 0, 0, 0).ok()?;
                WinHttpReceiveResponse(request, std::ptr::null_mut()).ok()?;
                let mut status = 0u32;
                let mut len = 4u32;
                WinHttpQueryHeaders(
                    request,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status as *mut u32 as _),
                    &mut len,
                    std::ptr::null_mut(),
                )
                .ok()?;
                if status != 200 {
                    return None;
                }
                read_body(max, deadline, |buf| {
                    let mut n = 0u32;
                    WinHttpReadData(request, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).ok()?;
                    Some(n as usize)
                })
            })();
            if !request.is_null() {
                let _ = WinHttpCloseHandle(request);
            }
            let _ = WinHttpCloseHandle(connect);
            read
        })();
        let _ = WinHttpCloseHandle(session);
        body
    }
}

/// The manifest from one host, if it is there and signed by the release key.
fn fetch(source: &str) -> Option<Manifest> {
    let deadline = Instant::now() + FETCH_WITHIN;
    let text = get(&format!("{source}.txt"), MAX_MANIFEST as u64, deadline)?;
    let signature = get(&format!("{source}.sig"), 64, deadline)?;
    if !verify(&text, &signature) {
        return None;
    }
    parse(std::str::from_utf8(&text).ok()?)
}

/// The newest verified release on either host, when it is newer than this one. A host
/// offering an older version, as one replaying an old manifest would, is ignored.
pub fn check() -> Option<Manifest> {
    crate::manifest::newest(SOURCES.iter().filter_map(|s| fetch(s)), current())
}

/// Downloads the release, checks its size and SHA-256 against the signed manifest, and
/// returns it opened read-only with writes shut out, so it cannot change between the
/// check and its start. The handle is closed once the new copy has started.
pub fn download(m: &Manifest) -> Option<(String, File)> {
    let dir = format!("{}\\update", crate::settings::Settings::dir()?);
    files::create_dirs(&dir).ok()?;
    let path = format!("{dir}\\goby-{}.exe", show(m.version));
    let deadline = Instant::now() + DOWNLOAD_WITHIN;
    let body = m.urls.iter().find_map(|url| get(url, m.size, deadline).filter(|b| b.len() as u64 == m.size))?;
    if sha256(&body) != Some(m.sha256) || !files::write(&path, &body) {
        return None;
    }
    let file = File::locked(&path)?;
    let again = file.read_all()?;
    (sha256(&again) == Some(m.sha256)).then_some((path, file))
}

/// Leftover downloads of earlier updates.
pub fn tidy() {
    if let Some(dir) = crate::settings::Settings::dir() {
        files::remove_dir_all(&format!("{dir}\\update"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::manifest::hex32;

    #[test]
    fn a_body_arrives_whole_in_chunks_within_its_limits() {
        let data: Vec<u8> = (0..150_000u32).map(|i| i as u8).collect();
        let mut rest = &data[..];
        let body = read_body(u64::MAX, Instant::now() + Duration::from_secs(60), |buf| {
            let n = rest.len().min(buf.len()).min(40_000);
            buf[..n].copy_from_slice(&rest[..n]);
            rest = &rest[n..];
            Some(n)
        });
        assert_eq!(body.as_deref(), Some(&data[..]));
        assert!(
            read_body(10, Instant::now() + Duration::from_secs(60), |buf| {
                buf[..8].fill(1);
                Some(8)
            })
            .is_none()
        );
        assert!(read_body(u64::MAX, Instant::now() + Duration::from_secs(60), |_| None).is_none());
    }

    #[test]
    fn a_trickling_body_is_cut_off_once_the_deadline_has_passed() {
        let gone = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        let mut reads = 0;
        let body = read_body(u64::MAX, gone, |buf| {
            reads += 1;
            buf[0] = 1;
            Some(1)
        });
        assert!(body.is_none());
        assert_eq!(reads, 1);
    }

    #[test]
    fn sha256_matches_the_standard_vector() {
        let expected = hex32("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap();
        assert_eq!(sha256(b"abc"), Some(expected));
    }

    /// `cargo test --release live_release -- --ignored --nocapture`: both hosts serve a
    /// manifest of the latest release signed by the release key, and the executable each
    /// one names downloads with the size and SHA-256 the manifest promises.
    #[test]
    #[ignore = "network"]
    fn live_release() {
        for source in SOURCES {
            let m = fetch(source).unwrap_or_else(|| panic!("no signed manifest at {source}"));
            let (path, _lock) = download(&m).expect("download that matches the manifest");
            println!("{source}: {} ({} bytes) -> {path}", show(m.version), m.size);
        }
    }

    /// A throwaway key, a manifest and its signature, made with OpenSSL the way releases
    /// are signed: `openssl dgst -sha256 -sign`, the DER signature rewritten as r then s.
    #[test]
    fn a_signature_must_come_from_the_key_and_cover_every_byte() {
        let key = include_bytes!("../tests/update/key.bin");
        let message = include_bytes!("../tests/update/goby-update.txt");
        let signature = include_bytes!("../tests/update/goby-update.sig");
        assert!(verify_with(key, message, signature));
        // One flipped bit anywhere in the manifest, or in its signature, and nothing passes.
        for i in 0..message.len() {
            for bit in 0..8u8 {
                let mut changed = message.to_vec();
                changed[i] ^= 1 << bit;
                assert!(!verify_with(key, &changed, signature), "manifest byte {i}, bit {bit}");
            }
        }
        for i in 0..signature.len() {
            for bit in 0..8u8 {
                let mut forged = signature.to_vec();
                forged[i] ^= 1 << bit;
                assert!(!verify_with(key, message, &forged), "signature byte {i}, bit {bit}");
            }
        }
        // A newer version written into a manifest that was signed as another: refused.
        let bumped = std::str::from_utf8(message).unwrap().replace("9.9.9", "9.9.10");
        assert!(!verify_with(key, bumped.as_bytes(), signature));
        // Truncated or padded signatures never reach the key.
        let mut padded = signature.to_vec();
        padded.push(0);
        for forged in [&signature[..63], &signature[..0], &padded[..]] {
            assert!(!verify_with(key, message, forged), "a {} byte signature", forged.len());
        }
        // The test key is not the release key: Goby itself would refuse this manifest.
        assert!(!verify(message, signature));
    }
}
