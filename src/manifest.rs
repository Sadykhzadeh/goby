//! The update manifest: its format, its version numbers, the choice of the newest release and
//! when it is time to look for one.
//! Nothing here calls Windows, so the rules sit apart from the signature check and the
//! fetching, which stay in update.rs.

use std::time::Duration;

use crate::settings::whole;

/// Larger than any real manifest; a host sending more is not trusted with it.
pub const MAX_MANIFEST: usize = 4 * 1024;
/// Larger than any real executable.
pub const MAX_EXE: u64 = 32 * 1024 * 1024;

pub type Version = (u32, u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: Version,
    pub size: u64,
    pub sha256: [u8; 32],
    /// Where the executable can be downloaded, tried in order.
    pub urls: Vec<String>,
}

impl Manifest {
    /// The executable from the first address that serves the right one: `get` downloads an
    /// address and `hash` is a file's SHA-256. A host with a wrong file is passed over like
    /// one that is down.
    pub fn first_right(
        &self,
        get: impl FnMut(&String) -> Option<Vec<u8>>,
        hash: impl Fn(&[u8]) -> Option<[u8; 32]>,
    ) -> Option<Vec<u8>> {
        self.urls.iter().filter_map(get).find(|b| b.len() as u64 == self.size && hash(b) == Some(self.sha256))
    }
}

/// A number as the release is written: digits only, and no leading zero before another digit.
/// `whole` also takes a `+` and zeros in front, which a manifest never carries.
fn plain(s: &str) -> Option<u64> {
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    whole(s).filter(|_| !s.starts_with('+'))
}

pub fn parse_version(s: &str) -> Option<Version> {
    let mut parts = s.trim().split('.').map(|p| plain(p).and_then(|n| u32::try_from(n).ok()));
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

pub fn current() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

pub fn show(v: Version) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

pub fn hex32(s: &str) -> Option<[u8; 32]> {
    let s = s.as_bytes();
    if s.len() != 64 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = [0u8; 32];
    for (i, pair) in s.chunks(2).enumerate() {
        out[i] = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(out)
}

/// `https://` and then a host: an address with nothing before the first `/` is no address.
fn https(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && !url.contains(char::is_whitespace)
}

/// The manifest, strictly: a header line, then `version`, `size`, `sha256` and one or more
/// `url` lines. Anything else, an http address or a size past the limit is refused whole.
pub fn parse(text: &str) -> Option<Manifest> {
    if text.len() > MAX_MANIFEST {
        return None;
    }
    let mut lines = text.lines();
    if lines.next()? != "goby update" {
        return None;
    }
    let (mut version, mut size, mut sha256, mut urls) = (None, None, None, Vec::new());
    for line in lines.filter(|l| !l.is_empty()) {
        let (key, value) = line.split_once(' ')?;
        match key {
            "version" if version.is_none() => version = Some(parse_version(value)?),
            "size" if size.is_none() => size = Some(plain(value).filter(|s| (1..=MAX_EXE).contains(s))?),
            "sha256" if sha256.is_none() => sha256 = Some(hex32(value)?),
            "url" if https(value) => urls.push(value.to_string()),
            _ => return None,
        }
    }
    (!urls.is_empty()).then_some(())?;
    Some(Manifest { version: version?, size: size?, sha256: sha256?, urls })
}

/// A day, give or take the hour a computer happens to start at.
const EVERY: u64 = 20 * 60 * 60;

/// Whether a check is due. A last check that lies in the future, as after the clock was set
/// back, is due at once: a check then records the real time, so the wait starts over.
pub fn due(now: u64, last: u64) -> bool {
    now < last || now - last >= EVERY
}

/// How long to wait before asking again after `tries` checks in a row that nobody answered:
/// a minute, then twice as long each time, up to a day.
pub fn retry_after(tries: u32) -> Duration {
    Duration::from_secs((60 << tries.min(11)).min(EVERY))
}

/// The newest of `found` that is newer than `current`. A release equal to the running one is
/// not an update, and an older one, as a replayed manifest would offer, is ignored.
pub fn newest(found: impl IntoIterator<Item = Manifest>, current: Version) -> Option<Manifest> {
    found.into_iter().filter(|m| m.version > current).max_by_key(|m| m.version)
}

/// What asking the hosts for a newer release came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Checked {
    /// No host gave a signed manifest, as when the network is not up yet. Nothing was checked,
    /// so this must not count as the day's check.
    Unanswered,
    /// The running version is the newest one.
    UpToDate,
    Newer(Manifest),
}

/// What the hosts' answers say; a host that gave no signed manifest answers `None`.
pub fn weigh(answers: impl IntoIterator<Item = Option<Manifest>>, current: Version) -> Checked {
    let found: Vec<Manifest> = answers.into_iter().flatten().collect();
    if found.is_empty() {
        return Checked::Unanswered;
    }
    newest(found, current).map_or(Checked::UpToDate, Checked::Newer)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986";

    fn manifest(extra: &str) -> String {
        format!("goby update\nversion 1.2.3\nsize 1000\nsha256 {SHA}\nurl https://example.org/a.exe\n{extra}")
    }

    fn with(from: &str, to: &str) -> String {
        manifest("").replace(from, to)
    }

    #[test]
    fn a_well_formed_manifest_parses() {
        let m = parse(&manifest("url https://example.net/b.exe\n")).unwrap();
        assert_eq!(m.version, (1, 2, 3));
        assert_eq!(m.size, 1000);
        assert_eq!(m.sha256[0], 0x39);
        assert_eq!(m.urls, ["https://example.org/a.exe", "https://example.net/b.exe"]);
    }

    #[test]
    fn the_signed_fixture_is_a_manifest_this_parser_reads() {
        let text = include_str!("../tests/update/goby-update.txt");
        let m = parse(text).expect("the fixture the signature test checks");
        assert_eq!((m.version, m.size), ((9, 9, 9), 1000));
    }

    #[test]
    fn anything_unexpected_refuses_the_whole_manifest() {
        assert!(parse(&manifest("url http://example.org/plain.exe\n")).is_none());
        assert!(parse(&manifest("run calc.exe\n")).is_none());
        assert!(parse(&manifest("version 9.9.9\n")).is_none());
        assert!(parse(&with("goby update", "goby")).is_none());
        assert!(parse(&with("size 1000", "size 999999999")).is_none());
        assert!(parse(&with(SHA, "abc")).is_none());
        assert!(parse("goby update\nversion 1.2.3\nsize 10\nsha256 00\n").is_none());
    }

    #[test]
    fn a_host_with_a_wrong_file_is_passed_over() {
        // Stands in for SHA-256: thirty-two times the first byte.
        let hash = |b: &[u8]| b.first().map(|b| [*b; 32]);
        let hosts = ["https://down.test/a", "https://short.test/a", "https://other.test/a", "https://right.test/a"];
        let mut m = Manifest { version: (1, 2, 3), size: 4, sha256: [7; 32], urls: hosts.map(String::from).to_vec() };
        let serve = |url: &String| match url.as_str() {
            "https://down.test/a" => None,
            "https://short.test/a" => Some(vec![7; 3]),
            "https://other.test/a" => Some(vec![8; 4]),
            _ => Some(vec![7; 4]),
        };
        assert_eq!(m.first_right(serve, hash), Some(vec![7; 4]));
        assert_eq!(m.first_right(serve, |_| None), None, "a hash that was not computed matches nothing");
        m.urls.pop();
        assert_eq!(m.first_right(serve, hash), None);
    }

    #[test]
    fn a_missing_field_or_a_repeated_one_refuses_the_manifest() {
        let sha = format!("sha256 {SHA}");
        for line in ["version 1.2.3", "size 1000", sha.as_str(), "url https://example.org/a.exe"] {
            assert!(parse(&with(&format!("{line}\n"), "")).is_none(), "without {line}");
        }
        assert!(parse(&manifest("size 1000\n")).is_none(), "size twice");
        assert!(parse(&manifest(&format!("sha256 {SHA}\n"))).is_none(), "sha256 twice");
        assert!(parse(&manifest("version 1.2.3\n")).is_none(), "version twice");
        assert!(parse(&manifest("version\n")).is_none(), "a key with no value");
        assert!(parse(&with("size 1000", "size 1000 ")).is_none(), "a trailing space is not a number");
    }

    #[test]
    fn the_header_is_exact_and_blank_lines_are_skipped() {
        assert!(parse(&with("goby update", "Goby update")).is_none());
        assert!(parse(&with("goby update", "goby update ")).is_none());
        assert!(parse(&with("goby update\n", "goby update\n\n")).is_some());
        assert!(parse(&with("goby update\n", "goby update\r\n")).is_some(), "CRLF is what Windows writes");
        assert!(parse("").is_none());
    }

    #[test]
    fn urls_must_be_https_with_a_host_and_no_blanks() {
        for url in [
            "http://example.org/a.exe",
            "HTTPS://example.org/a.exe",
            "ftp://example.org/a.exe",
            "file:///C:/a.exe",
            "javascript:alert(1)",
            "https:/example.org/a.exe",
            "//example.org/a.exe",
            "https://",
            "https:///a.exe",
            "https://example.org/a b.exe",
            "https://example.org/a\tb.exe",
            "https://example.org/a\rb.exe",
        ] {
            assert!(parse(&with("https://example.org/a.exe", url)).is_none(), "{url:?} was accepted");
        }
        // Any host: the signature is what decides where a release comes from, not the URL.
        assert!(parse(&with("https://example.org/a.exe", "https://elsewhere.test/a.exe")).is_some());
        assert!(parse(&with("url https://example.org/a.exe", "url  https://example.org/a.exe")).is_none());
    }

    #[test]
    fn sizes_are_bounded_by_the_largest_executable_goby_allows() {
        let size = |n: &str| parse(&with("size 1000", &format!("size {n}")));
        assert_eq!(size("1").map(|m| m.size), Some(1));
        assert_eq!(size(&MAX_EXE.to_string()).map(|m| m.size), Some(MAX_EXE));
        assert!(size(&(MAX_EXE + 1).to_string()).is_none());
        assert!(size("0").is_none());
        assert!(size("1e3").is_none());
        assert!(size("18446744073709551616").is_none());
    }

    #[test]
    fn hashes_are_64_hex_digits() {
        let hash = |h: &str| parse(&with(SHA, h)).map(|m| m.sha256);
        assert_eq!(hash(&SHA.to_uppercase()), hash(SHA), "either case is the same hash");
        assert!(hash(&SHA[..63]).is_none());
        assert!(hash(&format!("{SHA}0")).is_none());
        assert!(hash(&format!("{}g", &SHA[..63])).is_none());
        assert!(hash(&format!("{} ", &SHA[..63])).is_none());
    }

    #[test]
    fn a_manifest_past_the_size_limit_is_refused_before_it_is_read() {
        let link = "url https://example.org/a.exe\n";
        let mut big = manifest("");
        while big.len() <= MAX_MANIFEST {
            big.push_str(link);
        }
        assert!(parse(&big).is_none());
        assert!(parse(&"url https://example.org/a.exe\n".repeat(10 * 1024 * 1024 / 30)).is_none(), "10 MB");
        let mut exact = manifest("");
        exact.push_str(&"\n".repeat(MAX_MANIFEST - exact.len()));
        assert_eq!(exact.len(), MAX_MANIFEST);
        assert!(parse(&exact).is_some(), "the limit itself is allowed");
    }

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version(" 1.2.3 "), Some((1, 2, 3)));
        assert_eq!(parse_version("4294967295.0.0"), Some((u32::MAX, 0, 0)));
        assert_eq!(parse_version("4294967296.0.0"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("1.x.3"), None);
        assert_eq!(parse_version("1..3"), None);
        assert_eq!(parse_version("-1.2.3"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(show((0, 3, 0)), "0.3.0");
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let at = |v: &str| parse(&with("version 1.2.3", &format!("version {v}"))).unwrap();
        let now = (1, 2, 3);
        assert!(newest([at("1.2.3")], now).is_none(), "the same version is not an update");
        assert!(newest([at("1.2.2")], now).is_none(), "an older one replayed is ignored");
        assert_eq!(newest([at("1.2.4")], now).map(|m| m.version), Some((1, 2, 4)));
        // Two hosts answer: the newer wins, whichever comes first.
        let found = [at("1.2.5"), at("1.3.0"), at("1.2.4")];
        assert_eq!(newest(found, now).map(|m| m.version), Some((1, 3, 0)));
        assert_eq!(newest([at("0.10.0"), at("0.9.9")], (0, 9, 9)).map(|m| m.version), Some((0, 10, 0)));
        assert!(newest(Vec::new(), now).is_none());
    }

    #[test]
    fn a_check_that_reached_nobody_is_told_from_one_that_found_nothing_newer() {
        let at = |v: &str| parse(&with("version 1.2.3", &format!("version {v}")));
        let now = (1, 2, 3);
        assert_eq!(weigh([None, None], now), Checked::Unanswered);
        assert_eq!(weigh([], now), Checked::Unanswered);
        assert_eq!(weigh([at("1.2.3"), None], now), Checked::UpToDate, "one host is enough");
        assert_eq!(weigh([None, at("1.2.2")], now), Checked::UpToDate, "an older release is an answer too");
        assert_eq!(weigh([None, at("1.2.4")], now), Checked::Newer(at("1.2.4").unwrap()));
    }

    #[test]
    fn an_unanswered_check_is_repeated_soon_and_then_less_and_less_often() {
        let minutes = |tries: u32| retry_after(tries).as_secs() / 60;
        assert_eq!([0, 1, 2, 6].map(minutes), [1, 2, 4, 64]);
        for tries in [11, 63, 64, u32::MAX] {
            assert_eq!(retry_after(tries).as_secs(), EVERY, "after {tries} tries");
        }
    }

    /// The release writes the version from Cargo.toml and the size from the file's length, both
    /// plain decimal: a number written any other way did not come from it.
    #[test]
    fn a_plus_sign_or_leading_zeros_are_refused_as_the_format_is_strict() {
        let version = |v: &str| parse(&with("version 1.2.3", &format!("version {v}"))).map(|m| m.version);
        assert_eq!(version("0.0.0"), Some((0, 0, 0)), "a lone zero is a number");
        assert_eq!(version("10.20.30"), Some((10, 20, 30)));
        for bad in ["+1.2.3", "1.+2.3", "1.2.+3", "01.2.3", "1.02.3", "1.2.03", "007.0.0", "1.2.00", "0.0.00"] {
            assert_eq!(version(bad), None, "{bad:?} was accepted");
        }
        let size = |n: &str| parse(&with("size 1000", &format!("size {n}"))).map(|m| m.size);
        assert_eq!(size("1000"), Some(1000));
        for bad in ["+1000", "01000", "00", "007"] {
            assert_eq!(size(bad), None, "size {bad:?} was accepted");
        }
        assert_eq!(parse_version(" 1.2.3 "), Some((1, 2, 3)), "the surrounding blanks are still trimmed");
        assert_eq!(parse_version("+1.2.3"), None);
        assert_eq!(parse_version("007"), None);
        assert_eq!(parse_version("0.6.0"), Some((0, 6, 0)), "what Cargo.toml says today");
    }

    #[test]
    fn a_check_waits_a_day_and_is_due_again_when_the_clock_went_back() {
        let last = 1_800_000_000;
        assert!(!due(last, last));
        assert!(!due(last + EVERY - 1, last));
        assert!(due(last + EVERY, last));
        assert!(due(last - 1, last));
        assert!(due(last - 365 * 24 * 60 * 60, last));
        assert!(due(0, u64::MAX));
        assert!(!due(u64::MAX, u64::MAX - EVERY + 1));
    }
}
