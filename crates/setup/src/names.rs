//! The fixed names of what setup installs, and the commands it writes down for Windows.
//!
//! Nothing here comes from outside the program but the folders that Windows names, and those
//! are taken only as a [`FolderPath`].

#![forbid(unsafe_code)]

/// The name of CCOmem's own folder: inside the machine's program folder, inside its
/// program-data folder, and inside a person's local application-data folder.
pub const FOLDER: &str = "CCOmem";

/// The folder of the reader, inside CCOmem's folder in the machine's program-data folder.
pub const READER_FOLDER: &str = "reader";

/// The reader's program file.
pub const READER_FILE: &str = "ccomem-reader.exe";

/// The app's program file.
pub const APP_FILE: &str = "ccomem.exe";

/// The app's program file without a console window: the one that starts at sign-in.
pub const QUIET_APP_FILE: &str = "ccomemw.exe";

/// The name under which setup keeps a copy of itself in the install folder.
pub const SETUP_FILE: &str = "ccomem-setup.exe";

/// The file of CCOmem's entry in Windows' Start menu. The entry has the name without the end.
pub const START_MENU_FILE: &str = "CCOmem.lnk";

/// The folder of the Start menu that everybody on a PC has, inside the machine's program-data
/// folder. It is Windows' own, and the entries of other programs lie in it too.
pub(crate) const START_MENU_FOLDERS: [&str; 4] = ["Microsoft", "Windows", "Start Menu", "Programs"];

/// The name of the reader's service.
pub const SERVICE: &str = "CCOmemReader";

/// The name of the entry in Windows' list of installed programs, and of the entry among a
/// person's sign-in programs.
pub const ENTRY: &str = "CCOmem";

/// The settings file in CCOmem's folder of a person.
pub const SETTINGS_FILE: &str = "settings.json";

/// The key of the settings under which the choice of start is kept.
pub const START_KEY: &str = "start";

/// The longest path of a folder that is taken, in the units Windows counts. It leaves room
/// for the names of CCOmem's folder and of a file in it.
const LONGEST_PATH: usize = 200;

/// The full path of a folder on a drive, as Windows names it: `X:\Program Files`.
///
/// Setup takes the folders that Windows names only as this. A value of this type is a drive
/// letter, a colon, and one or more names with one backslash before each. No name is empty,
/// `.` or `..`, or begins or ends with a blank or ends with a dot. No character in it is a
/// double quote, another sign that Windows forbids in a name, a control character, or one
/// that cannot be seen. So the path can stand between double quotes in a command, and on a
/// printed line, and be read as nothing but itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPath(String);

impl FolderPath {
    /// Takes the path of a folder as Windows gave it. One backslash at its end is cut off.
    /// Anything that is not such a path gives nothing.
    pub fn new(path: &str) -> Option<FolderPath> {
        let path = path.strip_suffix('\\').unwrap_or(path);
        if path.encode_utf16().count() > LONGEST_PATH {
            return None;
        }

        let mut parts = path.split('\\');
        let drive = parts.next()?.as_bytes();
        let on_a_drive = matches!(drive, [letter, b':'] if letter.is_ascii_alphabetic());
        let mut names = parts.peekable();
        let good = on_a_drive && names.peek().is_some() && names.all(is_a_name);
        good.then(|| FolderPath(path.to_string()))
    }

    /// The path as text. It has no backslash at its end.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// CCOmem's own folder inside this folder.
    pub fn ccomem(&self) -> FolderPath {
        self.with(FOLDER)
    }

    /// The reader's folder inside this folder. It is meant for CCOmem's data folder.
    pub fn reader(&self) -> FolderPath {
        self.with(READER_FOLDER)
    }

    /// The folder of everybody's Start menu inside this folder. It is meant for the machine's
    /// program-data folder.
    pub fn start_menu(&self) -> FolderPath {
        START_MENU_FOLDERS
            .into_iter()
            .fold(self.clone(), |folder, name| folder.with(name))
    }

    /// The folder with one of the fixed names of this module inside this folder.
    fn with(&self, name: &'static str) -> FolderPath {
        FolderPath(format!("{}\\{name}", self.0))
    }
}

/// Whether a text can be the name of one folder in a [`FolderPath`].
fn is_a_name(name: &str) -> bool {
    let plain = |character: char| {
        !character.is_control()
            && !"<>:\"/\\|?*".contains(character)
            && !matches!(
                character,
                '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{feff}'
            )
    };
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with(' ')
        && !name.ends_with([' ', '.'])
        && name.chars().all(plain)
}

/// A program file in a folder with the words it is started with, as one command. The path
/// stands between double quotes.
pub(crate) fn command(folder: &str, file: &str, words: &str) -> String {
    format!("\"{folder}\\{file}\" {words}")
}

/// The words that the reader's service is started with: a service that Windows starts, or
/// one that is started when a program asks for it and ends by itself when none uses it.
pub(crate) fn reader_words(on_demand: bool) -> &'static str {
    if on_demand {
        "service --on-demand"
    } else {
        "service"
    }
}

/// The command of the reader's service.
pub fn reader_command(install_folder: &FolderPath, on_demand: bool) -> String {
    command(
        install_folder.as_str(),
        READER_FILE,
        reader_words(on_demand),
    )
}

/// The command that removes CCOmem. It stands in the entry of Windows' list of installed
/// programs.
pub fn uninstall_command(install_folder: &FolderPath) -> String {
    command(install_folder.as_str(), SETUP_FILE, UNINSTALL_WORD)
}

/// The install folder between double quotes, as the entry of Windows' list of installed
/// programs names it.
pub fn quoted_folder(install_folder: &FolderPath) -> String {
    format!("\"{}\"", install_folder.as_str())
}

/// The command that starts the app when a person signs in to Windows.
pub fn sign_in_command(install_folder: &FolderPath) -> String {
    command(install_folder.as_str(), QUIET_APP_FILE, RUN_WORD)
}

/// The command of the entry in the Start menu. It opens CCOmem's window.
pub fn start_menu_command(install_folder: &FolderPath) -> String {
    command(install_folder.as_str(), QUIET_APP_FILE, SHOW_WORD)
}

/// What a person types into a console to start the app with these words: its name alone where a
/// console finds it on the search path, and else its whole path.
pub fn typed_command(install_folder: &FolderPath, by_name: bool, words: &[&str]) -> String {
    let words = words.join(" ");
    match APP_FILE.strip_suffix(".exe") {
        Some(name) if by_name => format!("{name} {words}"),
        _ => command(install_folder.as_str(), APP_FILE, &words),
    }
}

/// The word that the app is started with to say how it stands.
pub(crate) const STATUS_WORD: &str = "status";

/// The word that the app is started with to go on in the background.
pub(crate) const START_WORD: &str = "start";

/// The word that the installed setup program is started with to remove CCOmem.
pub(crate) const UNINSTALL_WORD: &str = "uninstall";

/// The word that the app is started with at sign-in.
pub(crate) const RUN_WORD: &str = "run";

/// The word that the app is started with to open its window. The one that runs already opens it,
/// when there is one.
pub(crate) const SHOW_WORD: &str = "show";

/// The word that the app is started with to link this PC to an account.
pub(crate) const LINK_WORD: &str = "link";

/// The word that the app is started with to end the one that runs for this account.
pub(crate) const STOP_WORD: &str = "stop";

/// The word that the app is started with to end that link.
pub(crate) const UNLINK_WORD: &str = "unlink";

/// The words that the app is started with to set up Home Assistant.
pub(crate) const HOME_ASSISTANT_WORDS: [&str; 2] = ["ha", "setup"];

#[cfg(test)]
mod tests {
    use super::{
        reader_command, sign_in_command, uninstall_command, FolderPath, APP_FILE, ENTRY, FOLDER,
        QUIET_APP_FILE, READER_FILE, READER_FOLDER, SERVICE, SETTINGS_FILE, SETUP_FILE, START_KEY,
        START_MENU_FILE,
    };
    use crate::carried::NAMES;

    #[test]
    fn the_names_are_the_ones_of_the_design() {
        assert_eq!(FOLDER, "CCOmem");
        assert_eq!(READER_FOLDER, "reader");
        assert_eq!(READER_FILE, "ccomem-reader.exe");
        assert_eq!(APP_FILE, "ccomem.exe");
        assert_eq!(QUIET_APP_FILE, "ccomemw.exe");
        assert_eq!(SETUP_FILE, "ccomem-setup.exe");
        assert_eq!(START_MENU_FILE, "CCOmem.lnk");
        assert_eq!(SERVICE, "CCOmemReader");
        assert_eq!(ENTRY, "CCOmem");
        assert_eq!(SETTINGS_FILE, "settings.json");
        assert_eq!(START_KEY, "start");
    }

    /// The reader and the app that are named here are among the files that setup carries.
    #[test]
    fn the_named_programs_are_carried() {
        assert!(NAMES.contains(&READER_FILE));
        assert!(NAMES.contains(&APP_FILE));
        assert!(NAMES.contains(&QUIET_APP_FILE));
        assert!(!NAMES.contains(&SETUP_FILE));
    }

    #[test]
    fn a_full_path_on_a_drive_is_taken() {
        for path in [
            r"X:\Programs",
            r"x:\programs",
            r"X:\Program Files",
            r"X:\Program Files (x86)",
            r"X:\People\alpha\Local Data",
            r"X:\a",
            "X:\\Programme\u{e4}\u{3042}",
            r"X:\Programs.old\a-b_c",
        ] {
            let folder = FolderPath::new(path).unwrap_or_else(|| panic!("{path:?} was refused"));
            assert_eq!(folder.as_str(), path);
        }
    }

    /// Windows writes some folders with a backslash at the end. It is not part of the name.
    #[test]
    fn a_backslash_at_the_end_is_cut_off() {
        let folder = FolderPath::new("X:\\Programs\\").expect("a full path");

        assert_eq!(folder.as_str(), r"X:\Programs");
        assert_eq!(Some(folder), FolderPath::new(r"X:\Programs"));
    }

    /// What is not the full path of a folder on a drive, or could be read as more than a
    /// path once it stands in a command or on a printed line.
    #[test]
    fn anything_else_is_not_a_folder_path() {
        let long = format!(r"X:\{}", "a".repeat(300));
        for path in [
            "",
            " ",
            "X:",
            "X:\\",
            "X:\\\\",
            "X:Programs",
            "Programs",
            r"Programs\CCOmem",
            r"\Programs",
            r"\\example.com\share",
            r"\\?\X:\Programs",
            "X:/Programs",
            r"X:\Programs/CCOmem",
            r"XY:\Programs",
            r"1:\Programs",
            r"X:\Programs\\CCOmem",
            r"X:\Programs\.",
            r"X:\Programs\..",
            r"X:\Programs\..\Other",
            r"X:\.\Programs",
            "X:\\Pro\"grams",
            "X:\\Programs\" extra",
            "\"X:\\Programs\"",
            "X:\\Programs\n2. Do something else",
            "X:\\Programs\r",
            "X:\\Programs\t",
            "X:\\Pro\u{0}grams",
            "X:\\Programs\u{7f}",
            "X:\\Programs\u{1b}[2J",
            "X:\\Programs\u{202e}",
            "X:\\Programs\u{200b}",
            " X:\\Programs",
            "X:\\Programs ",
            "X:\\Programs \\CCOmem",
            long.as_str(),
        ] {
            assert_eq!(FolderPath::new(path), None, "{path:?} was taken");
        }
    }

    #[test]
    fn the_folders_of_ccomem_inside_a_folder() {
        let data = FolderPath::new(r"X:\Program Data").expect("a full path");

        let ours = data.ccomem();

        assert_eq!(ours.as_str(), r"X:\Program Data\CCOmem");
        assert_eq!(ours.reader().as_str(), r"X:\Program Data\CCOmem\reader");
        assert_eq!(Some(ours), FolderPath::new(r"X:\Program Data\CCOmem"));
    }

    /// The longest path that is taken still leaves room, below the 260 that Windows allows
    /// everywhere, for CCOmem's folder and the longest name that is written into it.
    #[test]
    fn the_longest_path_leaves_room_for_a_file() {
        let longest = format!(r"X:\{}", "a".repeat(197));
        let one_more = format!(r"X:\{}", "a".repeat(198));
        let folder = FolderPath::new(&longest).expect("200 characters are taken");
        assert_eq!(FolderPath::new(&one_more), None);

        // Characters outside the first 65,536 count twice, as Windows counts them.
        let wide = format!(r"X:\a{}", "\u{1f600}".repeat(98));
        let wider = format!(r"X:\{}", "\u{1f600}".repeat(99));
        assert_eq!(wide.chars().count(), 102);
        assert!(FolderPath::new(&wide).is_some());
        assert_eq!(wider.chars().count(), 102);
        assert_eq!(FolderPath::new(&wider), None);

        let in_it = folder.ccomem();
        for name in NAMES.into_iter().chain([SETUP_FILE, SETTINGS_FILE]) {
            let written = format!(r"{}\{name}.new", in_it.as_str());
            assert!(written.encode_utf16().count() < 260, "{name}");
        }
    }

    fn install_folder() -> FolderPath {
        FolderPath::new(r"X:\Program Files\CCOmem").expect("a full path")
    }

    #[test]
    fn the_commands_are_the_ones_of_the_design() {
        let install = install_folder();

        assert_eq!(
            reader_command(&install, false),
            r#""X:\Program Files\CCOmem\ccomem-reader.exe" service"#
        );
        assert_eq!(
            reader_command(&install, true),
            r#""X:\Program Files\CCOmem\ccomem-reader.exe" service --on-demand"#
        );
        assert_eq!(
            uninstall_command(&install),
            r#""X:\Program Files\CCOmem\ccomem-setup.exe" uninstall"#
        );
        assert_eq!(
            sign_in_command(&install),
            r#""X:\Program Files\CCOmem\ccomemw.exe" run"#
        );
    }

    /// In every command the path stands between two double quotes, and they are the only two
    /// in the command: whatever folder Windows names, the path is read as one word.
    #[test]
    fn every_path_stands_in_double_quotes() {
        for folder in [
            r"X:\Programs",
            r"X:\Program Files",
            r"X:\Program Files (x86)\Some Folder",
            r"X:\a b\c d\e f",
            r"X:\People\alpha & bravo\100% theirs",
            "X:\\Program Files\u{e4}",
        ] {
            let install = FolderPath::new(folder).expect("a full path").ccomem();
            for (command, file, words) in [
                (reader_command(&install, false), READER_FILE, " service"),
                (
                    reader_command(&install, true),
                    READER_FILE,
                    " service --on-demand",
                ),
                (uninstall_command(&install), SETUP_FILE, " uninstall"),
                (sign_in_command(&install), QUIET_APP_FILE, " run"),
            ] {
                let quoted = format!("\"{folder}\\CCOmem\\{file}\"");
                assert_eq!(command, format!("{quoted}{words}"), "{folder:?}");
                assert_eq!(command.matches('"').count(), 2, "{command:?}");
            }
        }
    }
}
