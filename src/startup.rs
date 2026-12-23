//! What Windows is told to run at sign-in, and what the entry it keeps says. The registry is
//! read and written in install.rs; nothing here calls Windows.

/// What Windows runs at sign-in: Goby in the tray, without the setup question a copy
/// outside the install folder would ask.
pub fn autostart_command(exe: &str, installed: bool) -> String {
    let portable = if installed { "" } else { " --portable" };
    format!("\"{exe}\"{portable} --tray")
}

/// Whether the entry's `command` starts `exe`, the copy that is asking. An entry outlives a
/// portable copy that was moved or deleted, and then starts nothing; beside a newer download
/// it starts the old one.
pub fn starts(command: &str, exe: &str) -> bool {
    command.strip_prefix('"').and_then(|c| c.split_once('"')).is_some_and(|(named, _)| named.eq_ignore_ascii_case(exe))
}

/// Task Manager marks an entry it switched off with an odd first byte.
pub fn approved(state: &[u8]) -> bool {
    state.first().is_none_or(|b| b % 2 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_starts_goby_in_the_tray_without_the_setup_question() {
        let exe = r"C:\Users\a\AppData\Local\Programs\Goby\goby.exe";
        assert_eq!(autostart_command(exe, true), r#""C:\Users\a\AppData\Local\Programs\Goby\goby.exe" --tray"#);
        assert_eq!(autostart_command(r"D:\tools\goby.exe", false), r#""D:\tools\goby.exe" --portable --tray"#);
    }

    #[test]
    fn an_entry_counts_only_for_the_copy_it_starts() {
        let exe = r"D:\tools\goby.exe";
        for installed in [true, false] {
            assert!(starts(&autostart_command(exe, installed), exe));
            assert!(starts(&autostart_command(r"d:\Tools\Goby.exe", installed), exe), "paths have no case");
        }
        let moved = autostart_command(r"D:\downloads\goby.exe", false);
        assert!(!starts(&moved, exe));
        assert!(!starts(&autostart_command(r"D:\tools\goby.exe.old", false), exe));
        for broken in ["", "\"", r"D:\tools\goby.exe --tray", "\"D:\\tools\\goby.exe"] {
            assert!(!starts(broken, exe), "{broken:?}");
        }
    }

    #[test]
    fn task_manager_switches_an_entry_off_with_an_odd_first_byte() {
        assert!(approved(&[2, 0, 0, 0]));
        assert!(approved(&[6, 0, 0, 0]));
        assert!(!approved(&[3, 0, 0, 0, 1, 2, 3, 4]));
        assert!(approved(&[]));
    }
}
