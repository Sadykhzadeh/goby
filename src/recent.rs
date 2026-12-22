//! Which of the programs Windows has seen use the microphone to show, and in what order, and
//! which running processes are theirs. The registry and the process list are read in apps.rs;
//! nothing here calls Windows.

use crate::host::MicApp;

/// Helpers and system processes that use the mic on someone else's behalf.
const IGNORED: [&str; 4] = ["rundll32.exe", "svchost.exe", "goby.exe", "audiodg.exe"];

/// The registry stores the path with `#` for every `\`.
pub fn exe_of(key: &str) -> Option<String> {
    let file = key.rsplit('#').next()?.to_ascii_lowercase();
    file.ends_with(".exe").then_some(file)
}

/// Newest entry per executable, most recently used first, without system helpers.
///
/// Built by insertion rather than with `sort_by`: the list is a few dozen entries, and
/// std's stable sort for `MicApp` came to 6.5 KB of code. Ties keep the registry's order,
/// as a stable sort would.
pub fn dedupe(found: Vec<MicApp>) -> Vec<MicApp> {
    let key = |a: &MicApp| (a.active, a.last_used);
    let mut out: Vec<MicApp> = Vec::with_capacity(found.len());
    for a in found {
        if IGNORED.contains(&a.exe.as_str()) {
            continue;
        }
        if let Some(i) = out.iter().position(|b| b.exe == a.exe) {
            if key(&a) <= key(&out[i]) {
                continue;
            }
            out.remove(i);
        }
        let at = out.iter().position(|b| key(b) < key(&a)).unwrap_or(out.len());
        out.insert(at, a);
    }
    out
}

/// Process ids of `exe` (lower-case file name) in a `processes()` snapshot.
pub fn pids_of(snapshot: &[(String, u32)], exe: &str) -> Vec<u32> {
    snapshot.iter().filter(|(name, _)| name == exe).map(|(_, pid)| *pid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::display_name;

    fn app(exe: &str, last_used: u64, active: bool) -> MicApp {
        MicApp { exe: exe.into(), name: display_name(exe), path: String::new(), last_used, active }
    }

    #[test]
    fn registry_keys_turn_into_executables() {
        let key =
            "C:#Program Files (x86)#Steam#steamapps#common#Counter-Strike Global Offensive#game#bin#win64#cs2.exe";
        assert_eq!(exe_of(key).as_deref(), Some("cs2.exe"));
        assert_eq!(exe_of("C:#Users#me#AppData#Local#Discord#app-1.0.9#Discord.exe").as_deref(), Some("discord.exe"));
        assert_eq!(exe_of("C:#tools#readme.txt"), None);
        assert_eq!(display_name("cs2.exe"), "Counter-Strike 2");
        assert_eq!(display_name("obs64.exe"), "OBS Studio");
        assert_eq!(display_name("audacity.exe"), "Audacity");
        assert_eq!(display_name("эфир.exe"), "эфир");
    }

    #[test]
    fn newest_entry_wins_and_active_apps_come_first() {
        let list = dedupe(vec![
            app("discord.exe", 10, false),
            app("discord.exe", 30, false),
            app("cs2.exe", 20, false),
            app("telegram.exe", 5, true),
            app("rundll32.exe", 99, false),
        ]);
        let order: Vec<_> = list.iter().map(|a| (a.exe.as_str(), a.last_used)).collect();
        assert_eq!(order, [("telegram.exe", 5), ("discord.exe", 30), ("cs2.exe", 20)]);
    }

    #[test]
    fn dedupe_matches_a_stable_sort_then_first_of_each() {
        fn reference(mut found: Vec<MicApp>) -> Vec<MicApp> {
            found.retain(|a| !IGNORED.contains(&a.exe.as_str()));
            found.sort_by(|a, b| b.active.cmp(&a.active).then(b.last_used.cmp(&a.last_used)));
            let mut seen = Vec::<String>::new();
            found.retain(|a| {
                let new = !seen.contains(&a.exe);
                seen.push(a.exe.clone());
                new
            });
            found
        }
        let exes = ["a.exe", "b.exe", "c.exe", "d.exe", "svchost.exe"];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..2000 {
            let len = next(12) as usize;
            // Few exes and few times, so duplicates and ties are common; the path tells
            // apart entries that are otherwise equal.
            let list: Vec<MicApp> = (0..len)
                .map(|i| MicApp { path: i.to_string(), ..app(exes[next(5) as usize], next(4), next(3) == 0) })
                .collect();
            assert_eq!(dedupe(list.clone()), reference(list));
        }
    }

    #[test]
    fn snapshot_lookup_matches_lower_case_names() {
        let snap = vec![("cs2.exe".to_string(), 10), ("discord.exe".to_string(), 11), ("discord.exe".to_string(), 12)];
        assert_eq!(pids_of(&snap, "discord.exe"), [11, 12]);
        assert!(pids_of(&snap, "obs64.exe").is_empty());
    }
}
