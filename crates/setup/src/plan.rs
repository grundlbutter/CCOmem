//! What an install would do on this PC, as numbered plain lines: the answer to the word
//! `plan`.
//!
//! [`plan`] is a pure function. It looks at nothing and changes nothing: what is known about
//! this PC is given to it as [`Facts`]. Its lines are made of the fixed sentences of
//! [`crate::sentences`], the fixed names of [`crate::names`], and the three folders that
//! Windows names.

#![forbid(unsafe_code)]

use crate::carried::NAMES;
use crate::names::{
    command, reader_words, FolderPath, ENTRY, FOLDER, QUIET_APP_FILE, READER_FILE, READER_FOLDER,
    RUN_WORD, SERVICE, SETTINGS_FILE, SETUP_FILE, SHOW_WORD, START_KEY, START_MENU_FILE,
    START_MENU_FOLDERS, UNINSTALL_WORD,
};
use crate::sentences as say;
use crate::words::{Choice, Service};

/// Whether a folder or a file is on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Nobody looked.
    NotLookedAt,
    /// It is not there.
    Absent,
    /// It is there.
    Present,
}

/// How Windows starts a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartType {
    /// Windows starts it by itself.
    Automatic,
    /// It is started when a program asks for it.
    OnDemand,
    /// It is switched off.
    Disabled,
    /// None of the three.
    Other,
}

/// Whether the reader's service is registered on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceSeen {
    /// Nobody looked.
    NotLookedAt,
    /// It is not registered.
    Absent,
    /// It is registered, with this start type.
    Present(StartType),
}

/// What is known about this PC before an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The machine's program folder, as Windows names it. `None`: Windows was not asked.
    pub program_folder: Option<FolderPath>,
    /// The machine's program-data folder, as Windows names it.
    pub program_data_folder: Option<FolderPath>,
    /// The local application-data folder of the person who runs setup, as Windows names it.
    pub local_data_folder: Option<FolderPath>,
    /// CCOmem's folder in the machine's program folder: the install folder.
    pub install_folder: Seen,
    /// The three programs in the install folder, in the order of [`crate::carried::NAMES`].
    pub programs: [Seen; 3],
    /// The copy of the setup program in the install folder.
    pub setup_copy: Seen,
    /// CCOmem's folder in the machine's program-data folder: the data folder.
    pub data_folder: Seen,
    /// The reader's folder in the data folder.
    pub reader_folder: Seen,
    /// CCOmem's folder in the person's local application-data folder, with their settings.
    pub settings_folder: Seen,
    /// The reader's service.
    pub service: ServiceSeen,
}

impl Facts {
    /// No fact at all: Windows was asked for no folder, and nobody looked at anything.
    pub fn not_looked_at() -> Facts {
        Facts {
            program_folder: None,
            program_data_folder: None,
            local_data_folder: None,
            install_folder: Seen::NotLookedAt,
            programs: [Seen::NotLookedAt; 3],
            setup_copy: Seen::NotLookedAt,
            data_folder: Seen::NotLookedAt,
            reader_folder: Seen::NotLookedAt,
            settings_folder: Seen::NotLookedAt,
            service: ServiceSeen::NotLookedAt,
        }
    }
}

/// Every step that an install with this choice would take on a PC of which these facts are
/// known, in the order in which it would take them, as numbered lines.
pub fn plan(facts: &Facts, choice: Choice) -> Vec<String> {
    let install = inside(
        shown(&facts.program_folder, say::PROGRAM_FOLDER_NOT_ASKED),
        FOLDER,
    );
    let data = inside(
        shown(
            &facts.program_data_folder,
            say::PROGRAM_DATA_FOLDER_NOT_ASKED,
        ),
        FOLDER,
    );
    let settings = inside(
        shown(&facts.local_data_folder, say::LOCAL_DATA_FOLDER_NOT_ASKED),
        FOLDER,
    );
    let programs = facts
        .programs
        .map(|program| within(facts.install_folder, program));
    let may_run = programs.iter().any(|program| *program != Seen::Absent);
    let mut steps = Vec::new();
    if may_run {
        steps.push(say::plan_end_the_app());
    }
    steps.push(say::PLAN_ASK_FOR_RIGHTS.to_string());

    // With administrator rights: what could end the install is looked at first, and the service
    // is stopped before anything of it is replaced.
    if may_run {
        steps.push(say::plan_check_nothing_runs(&install));
    }
    match facts.service {
        ServiceSeen::Present(_) => steps.push(say::plan_stop_service(SERVICE)),
        ServiceSeen::NotLookedAt => steps.push(say::plan_stop_service_if_any(SERVICE)),
        ServiceSeen::Absent => {}
    }

    // The install folder and the programs in it.
    steps.push(match facts.install_folder {
        Seen::Absent => say::plan_make_install_folder(&install),
        Seen::Present => say::plan_use_install_folder(&install),
        Seen::NotLookedAt => say::plan_make_or_use_folder(&install),
    });
    for (name, program) in NAMES.into_iter().zip(programs) {
        let file = inside(&install, name);
        steps.push(match program {
            Seen::Absent => say::plan_write_file(&file),
            Seen::Present => say::plan_replace_file(&file),
            Seen::NotLookedAt => say::plan_write_or_replace_file(&file),
        });
    }
    let setup_file = inside(&install, SETUP_FILE);
    steps.push(match within(facts.install_folder, facts.setup_copy) {
        Seen::Absent => say::plan_copy_setup(&setup_file),
        Seen::Present => say::plan_replace_setup(&setup_file),
        Seen::NotLookedAt => say::plan_copy_or_replace_setup(&setup_file),
    });

    // The data folder, and the reader's folder in it.
    let reader = inside(&data, READER_FOLDER);
    for (folder, seen) in [
        (&data, facts.data_folder),
        (&reader, within(facts.data_folder, facts.reader_folder)),
    ] {
        steps.push(match seen {
            Seen::Absent => say::plan_make_data_folder(folder),
            Seen::Present => say::plan_use_data_folder(folder),
            Seen::NotLookedAt => say::plan_make_or_use_folder(folder),
        });
    }

    // The service.
    steps.push(match (choice.service(), facts.service) {
        (Service::NoService, ServiceSeen::Absent) => say::plan_no_service(),
        (Service::NoService, ServiceSeen::Present(old)) => {
            say::plan_remove_service(SERVICE, named(old))
        }
        (Service::NoService, ServiceSeen::NotLookedAt) => say::plan_remove_service_if_any(SERVICE),
        (wanted, seen) => {
            let on_demand = wanted == Service::Manual;
            let (start, then) = if on_demand {
                (say::START_ON_DEMAND, say::PLAN_NOT_STARTED_NOW)
            } else {
                (say::START_AUTOMATIC, say::PLAN_STARTED_AT_ONCE)
            };
            let reader_command = command(&install, READER_FILE, reader_words(on_demand));
            match seen {
                ServiceSeen::Absent => {
                    say::plan_register_service(SERVICE, start, then, &reader_command)
                }
                ServiceSeen::Present(old) => {
                    say::plan_change_service(SERVICE, named(old), start, then, &reader_command)
                }
                ServiceSeen::NotLookedAt => {
                    say::plan_register_or_change_service(SERVICE, start, then, &reader_command)
                }
            }
        }
    });

    // The entry in Windows' list of installed programs.
    steps.push(say::plan_write_entry(&command(
        &install,
        SETUP_FILE,
        UNINSTALL_WORD,
    )));
    steps.push(say::plan_add_to_search_path(&install));
    let program_data = shown(
        &facts.program_data_folder,
        say::PROGRAM_DATA_FOLDER_NOT_ASKED,
    );
    let start_menu = START_MENU_FOLDERS
        .iter()
        .chain([&START_MENU_FILE])
        .fold(program_data.to_string(), |path, name| inside(&path, name));
    steps.push(say::plan_write_start_entry(
        &start_menu,
        &command(&install, QUIET_APP_FILE, SHOW_WORD),
    ));

    // As the person, without administrator rights: their settings and their sign-in entry.
    match facts.settings_folder {
        Seen::Absent => steps.push(say::plan_make_settings_folder(&settings)),
        Seen::NotLookedAt => steps.push(say::plan_make_settings_folder_if_missing(&settings)),
        Seen::Present => {}
    }
    steps.push(say::plan_keep_choices(
        START_KEY,
        choice.start(),
        &inside(&settings, SETTINGS_FILE),
    ));
    if choice == Choice::StartWithWindows {
        let app_command = command(&install, QUIET_APP_FILE, RUN_WORD);
        steps.push(say::plan_write_sign_in_entry(ENTRY, &app_command));
        steps.push(say::plan_ask_to_open_or_start());
    } else {
        steps.push(say::plan_remove_sign_in_entry(ENTRY));
        steps.push(say::plan_ask_to_open());
    }

    steps
        .iter()
        .zip(1..)
        .map(|(step, number)| say::numbered(number, step))
        .collect()
}

/// A folder as a line shows it: as Windows names it, or the words that stand for it while
/// Windows was not asked.
fn shown<'a>(folder: &'a Option<FolderPath>, not_asked: &'a str) -> &'a str {
    folder.as_ref().map_or(not_asked, FolderPath::as_str)
}

/// The folder or file with this name in a folder, as a line shows it.
fn inside(folder: &str, name: &str) -> String {
    format!("{folder}\\{name}")
}

/// What is known of a thing in a folder: nothing is in a folder that is not there, whatever
/// was said of the thing itself.
fn within(folder: Seen, thing: Seen) -> Seen {
    if folder == Seen::Absent {
        Seen::Absent
    } else {
        thing
    }
}

/// The words for the start type that a service has.
fn named(start: StartType) -> &'static str {
    match start {
        StartType::Automatic => say::START_AUTOMATIC,
        StartType::OnDemand => say::START_ON_DEMAND,
        StartType::Disabled => say::START_DISABLED,
        StartType::Other => say::START_OTHER,
    }
}

#[cfg(test)]
mod tests {
    use super::{plan, Facts, Seen, ServiceSeen, StartType};
    use crate::names::{
        reader_command, sign_in_command, start_menu_command, uninstall_command, FolderPath,
    };
    use crate::words::Choice;

    const RIGHTS: &str =
        "1. Ask Windows for administrator rights, once, unless setup was started with them.";

    /// Where a program of CCOmem may be there already, its end comes first.
    const APP_ENDS: &str = concat!(
        "1. Have the CCOmem that runs for this Windows account end. Setup starts it again at its ",
        "end. If setup was started with administrator rights, it leaves that out.",
    );
    const THEN_RIGHTS: &str =
        "2. Ask Windows for administrator rights, once, unless setup was started with them.";

    fn folder(path: &str) -> Option<FolderPath> {
        Some(FolderPath::new(path).expect("a full path"))
    }

    /// A PC that Windows was asked about, with no trace of CCOmem.
    fn nothing_there() -> Facts {
        Facts {
            program_folder: folder(r"X:\Program Files"),
            program_data_folder: folder(r"X:\ProgramData"),
            local_data_folder: folder(r"X:\People\alpha\Local Data"),
            install_folder: Seen::Absent,
            programs: [Seen::Absent; 3],
            setup_copy: Seen::Absent,
            data_folder: Seen::Absent,
            reader_folder: Seen::Absent,
            settings_folder: Seen::Absent,
            service: ServiceSeen::Absent,
        }
    }

    /// The same PC with CCOmem installed, its service registered with this start type.
    fn all_there(start: StartType) -> Facts {
        Facts {
            install_folder: Seen::Present,
            programs: [Seen::Present; 3],
            setup_copy: Seen::Present,
            data_folder: Seen::Present,
            reader_folder: Seen::Present,
            settings_folder: Seen::Present,
            service: ServiceSeen::Present(start),
            ..nothing_there()
        }
    }

    #[test]
    fn a_first_install() {
        let lines = plan(&nothing_there(), Choice::StartWithWindows);

        let expected = [
            RIGHTS,
            concat!(
                r"2. Make the folder X:\Program Files\CCOmem. Only administrators and the ",
                "system can change what is in it, and everybody else can read and run it.",
            ),
            r"3. Write X:\Program Files\CCOmem\ccomem-reader.exe.",
            r"4. Write X:\Program Files\CCOmem\ccomem.exe.",
            r"5. Write X:\Program Files\CCOmem\ccomemw.exe.",
            r"6. Copy this setup program to X:\Program Files\CCOmem\ccomem-setup.exe.",
            concat!(
                r"7. Make the folder X:\ProgramData\CCOmem. Only the system and ",
                "administrators can open it.",
            ),
            concat!(
                r"8. Make the folder X:\ProgramData\CCOmem\reader. Only the system and ",
                "administrators can open it.",
            ),
            concat!(
                r#"9. Register the service CCOmemReader: shown as "CCO Memory Service "#,
                "(reader)\", start type automatic, started at once. Its command: ",
                r#""X:\Program Files\CCOmem\ccomem-reader.exe" service"#,
            ),
            concat!(
                r#"10. Write the entry "CCOmem (CCO Memory Service)" for Windows' list of "#,
                "installed programs. Its removal command: ",
                r#""X:\Program Files\CCOmem\ccomem-setup.exe" uninstall"#,
            ),
            concat!(
                r"11. Add the folder X:\Program Files\CCOmem to the machine's search path, ",
                "unless it is in it already. So a console window that is opened from the Start ",
                "menu after that finds ccomem by its name.",
            ),
            concat!(
                r"12. Write CCOmem's entry in the Start menu, X:\ProgramData",
                r"\Microsoft\Windows\Start Menu\Programs\CCOmem.lnk. Only administrators can ",
                "change it. Its command: ",
                r#""X:\Program Files\CCOmem\ccomemw.exe" show"#,
            ),
            concat!(
                r"13. Make the folder X:\People\alpha\Local Data\CCOmem for your own CCOmem ",
                "settings. If setup was started with administrator rights, it leaves that out.",
            ),
            concat!(
                r#"14. Keep your answer to the notice and "start" = "windows" in "#,
                r"X:\People\alpha\Local Data\CCOmem\settings.json.",
                " If setup was started with administrator rights, it leaves that out.",
            ),
            concat!(
                "15. Write the sign-in entry CCOmem for your Windows account. Its command: ",
                r#""X:\Program Files\CCOmem\ccomemw.exe" run"#,
            ),
            concat!(
                "16. Ask in the last window whether to open CCOmem now, and start it with that ",
                "command when you only close the window. If setup was started with administrator ",
                "rights, it leaves that out.",
            ),
        ];
        assert_eq!(lines, expected);
    }

    #[test]
    fn a_repair_over_an_existing_install() {
        let lines = plan(&all_there(StartType::Automatic), Choice::StartWhenAsked);

        let expected = [
            APP_ENDS,
            THEN_RIGHTS,
            concat!(
                r"3. Check that no CCOmem program in the folder X:\Program Files\CCOmem is ",
                "still running except the reader. If one is, stop there and change nothing.",
            ),
            concat!(
                "4. Stop the service CCOmemReader if it is running, and wait up to 15 seconds ",
                "for it to stop.",
            ),
            concat!(
                r"5. Use the folder X:\Program Files\CCOmem, which is there already. It must ",
                "be a real folder that belongs to administrators, the system or Windows' own ",
                "installer, or setup stops here. Its access is set again: only administrators ",
                "and the system can change what is in it.",
            ),
            r"6. Replace X:\Program Files\CCOmem\ccomem-reader.exe.",
            r"7. Replace X:\Program Files\CCOmem\ccomem.exe.",
            r"8. Replace X:\Program Files\CCOmem\ccomemw.exe.",
            concat!(
                r"9. Replace X:\Program Files\CCOmem\ccomem-setup.exe with this setup ",
                "program, unless that is the one that is running.",
            ),
            concat!(
                r"10. Use the folder X:\ProgramData\CCOmem, which is there already. It must be ",
                "a real folder that belongs to administrators or the system, and it must be ",
                "empty or CCOmem must be installed already, or setup stops here. ",
                "Its access is set again: only the system and administrators can open it.",
            ),
            concat!(
                r"11. Use the folder X:\ProgramData\CCOmem\reader, which is there already. It ",
                "must be a real folder that belongs to administrators or the system, and it ",
                "must be empty or CCOmem must be installed already, or setup stops here. ",
                "Its access is set again: only the system and administrators can ",
                "open it.",
            ),
            concat!(
                "12. Change the service CCOmemReader, which is there already (start type: ",
                r#"automatic): shown as "CCO Memory Service (reader)", start type on demand, "#,
                "not started now. Its command: ",
                r#""X:\Program Files\CCOmem\ccomem-reader.exe" service --on-demand"#,
            ),
            concat!(
                r#"13. Write the entry "CCOmem (CCO Memory Service)" for Windows' list of "#,
                "installed programs. Its removal command: ",
                r#""X:\Program Files\CCOmem\ccomem-setup.exe" uninstall"#,
            ),
            concat!(
                r"14. Add the folder X:\Program Files\CCOmem to the machine's search path, ",
                "unless it is in it already. So a console window that is opened from the Start ",
                "menu after that finds ccomem by its name.",
            ),
            concat!(
                r"15. Write CCOmem's entry in the Start menu, X:\ProgramData",
                r"\Microsoft\Windows\Start Menu\Programs\CCOmem.lnk. Only administrators can ",
                "change it. Its command: ",
                r#""X:\Program Files\CCOmem\ccomemw.exe" show"#,
            ),
            concat!(
                r#"16. Keep your answer to the notice and "start" = "ask" in "#,
                r"X:\People\alpha\Local Data\CCOmem\settings.json.",
                " If setup was started with administrator rights, it leaves that out.",
            ),
            "17. Remove the sign-in entry CCOmem of your Windows account, if there is one.",
            concat!(
                "18. Ask in the last window whether to open CCOmem now. If setup was started ",
                "with administrator rights, it leaves that out.",
            ),
        ];
        assert_eq!(lines, expected);
    }

    /// `--no-service` on a PC with no trace of CCOmem.
    #[test]
    fn an_install_without_a_service() {
        let lines = plan(&nothing_there(), Choice::NoService);

        let with_a_service = plan(&nothing_there(), Choice::StartWhenAsked);
        assert_eq!(lines.len(), 16);
        assert_eq!(lines.len(), with_a_service.len());
        // All but the line of the service is as it is for "Start when I ask".
        for (at, (line, other)) in lines.iter().zip(&with_a_service).enumerate() {
            assert_eq!(line == other, at != 8, "line {}", at + 1);
        }
        assert_eq!(
            lines[8],
            concat!(
                "9. Register no service. Windows then asks for permission each time the ",
                "reader is started.",
            )
        );
        assert_eq!(
            lines[13],
            concat!(
                r#"14. Keep your answer to the notice and "start" = "ask" in "#,
                r"X:\People\alpha\Local Data\CCOmem\settings.json.",
                " If setup was started with administrator rights, it leaves that out.",
            )
        );
        assert_eq!(
            lines[14],
            "15. Remove the sign-in entry CCOmem of your Windows account, if there is one."
        );
    }

    /// `--no-service` over an install that has the service.
    #[test]
    fn without_a_service_the_old_one_goes() {
        let lines = plan(&all_there(StartType::OnDemand), Choice::NoService);

        assert_eq!(lines.len(), 18);
        assert_eq!(
            lines[3],
            concat!(
                "4. Stop the service CCOmemReader if it is running, and wait up to 15 seconds ",
                "for it to stop.",
            )
        );
        assert_eq!(
            lines[11],
            concat!(
                "12. Remove the service CCOmemReader, which is there (start type: on demand). ",
                "Windows then asks for permission each time the reader is started.",
            )
        );
        assert!(lines
            .iter()
            .all(|line| !line.contains("ccomem-reader.exe\"")));
    }

    /// Somebody made the data folder before setup ran. The plan says that it is there and
    /// what it must be, and that the reader's folder in it is still to be made.
    #[test]
    fn a_pc_where_the_data_folder_exists() {
        let facts = Facts {
            data_folder: Seen::Present,
            ..nothing_there()
        };

        let lines = plan(&facts, Choice::StartWithWindows);

        let first_install = plan(&nothing_there(), Choice::StartWithWindows);
        assert_eq!(lines.len(), first_install.len());
        for (at, (line, other)) in lines.iter().zip(&first_install).enumerate() {
            assert_eq!(line == other, at != 6, "line {}", at + 1);
        }
        assert_eq!(
            lines[6],
            concat!(
                r"7. Use the folder X:\ProgramData\CCOmem, which is there already. It must be ",
                "a real folder that belongs to administrators or the system, and it must be ",
                "empty or CCOmem must be installed already, or setup stops here. ",
                "Its access is set again: only the system and administrators can open it.",
            )
        );
        assert_eq!(
            lines[7],
            concat!(
                r"8. Make the folder X:\ProgramData\CCOmem\reader. Only the system and ",
                "administrators can open it.",
            )
        );
    }

    /// What the program prints until it looks at this PC.
    #[test]
    fn nothing_looked_at_yet() {
        let lines = plan(&Facts::not_looked_at(), Choice::StartWithWindows);

        let expected = [
            APP_ENDS,
            THEN_RIGHTS,
            concat!(
                r"3. Check that no CCOmem program in the folder <the machine's program folder>\CCOmem is ",
                "still running except the reader. If one is, stop there and change nothing.",
            ),
            concat!(
                "4. Stop the service CCOmemReader if there is one and it is running (not ",
                "looked at yet).",
            ),
            concat!(
                r"5. Make the folder <the machine's program folder>\CCOmem, or use it if it ",
                "is there already (not looked at yet).",
            ),
            concat!(
                r"6. Write <the machine's program folder>\CCOmem\ccomem-reader.exe, or ",
                "replace it if it is there already (not looked at yet).",
            ),
            concat!(
                r"7. Write <the machine's program folder>\CCOmem\ccomem.exe, or replace it ",
                "if it is there already (not looked at yet).",
            ),
            concat!(
                r"8. Write <the machine's program folder>\CCOmem\ccomemw.exe, or replace it ",
                "if it is there already (not looked at yet).",
            ),
            concat!(
                "9. Copy this setup program to ",
                r"<the machine's program folder>\CCOmem\ccomem-setup.exe, or replace the one ",
                "that is there (not looked at yet).",
            ),
            concat!(
                r"10. Make the folder <the machine's program data folder>\CCOmem, or use it ",
                "if it is there already (not looked at yet).",
            ),
            concat!(
                r"11. Make the folder <the machine's program data folder>\CCOmem\reader, or ",
                "use it if it is there already (not looked at yet).",
            ),
            concat!(
                "12. Register the service CCOmemReader, or change it if it is there already ",
                r#"(not looked at yet): shown as "CCO Memory Service (reader)", start type "#,
                "automatic, started at once. Its command: ",
                r#""<the machine's program folder>\CCOmem\ccomem-reader.exe" service"#,
            ),
            concat!(
                r#"13. Write the entry "CCOmem (CCO Memory Service)" for Windows' list of "#,
                "installed programs. Its removal command: ",
                r#""<the machine's program folder>\CCOmem\ccomem-setup.exe" uninstall"#,
            ),
            concat!(
                r"14. Add the folder <the machine's program folder>\CCOmem to the machine's ",
                "search path, unless it is in it already. So a console window that is opened ",
                "from the Start menu after that finds ccomem by its name.",
            ),
            concat!(
                r"15. Write CCOmem's entry in the Start menu, <the machine's program data folder>",
                r"\Microsoft\Windows\Start Menu\Programs\CCOmem.lnk. Only administrators can ",
                "change it. Its command: ",
                r#""<the machine's program folder>\CCOmem\ccomemw.exe" show"#,
            ),
            concat!(
                r"16. Make the folder <your local application data folder>\CCOmem for your ",
                "own CCOmem settings, if it is not there (not looked at yet). If setup was ",
                "started with administrator rights, it leaves that out.",
            ),
            concat!(
                r#"17. Keep your answer to the notice and "start" = "windows" in "#,
                r"<your local application data folder>\CCOmem\settings.json.",
                " If setup was started with administrator rights, it leaves that out.",
            ),
            concat!(
                "18. Write the sign-in entry CCOmem for your Windows account. Its command: ",
                r#""<the machine's program folder>\CCOmem\ccomemw.exe" run"#,
            ),
            concat!(
                "19. Ask in the last window whether to open CCOmem now, and start it with that ",
                "command when you only close the window. If setup was started with administrator ",
                "rights, it leaves that out.",
            ),
        ];
        assert_eq!(lines, expected);
    }

    /// With nothing looked at and no service wanted.
    #[test]
    fn nothing_looked_at_and_no_service() {
        let lines = plan(&Facts::not_looked_at(), Choice::NoService);

        assert_eq!(lines.len(), 19);
        assert_eq!(
            lines[11],
            concat!(
                "12. Register no service, and remove the service CCOmemReader if there is ",
                "one (not looked at yet). Windows then asks for permission each time the ",
                "reader is started.",
            )
        );
        assert_eq!(
            lines[17],
            "18. Remove the sign-in entry CCOmem of your Windows account, if there is one."
        );
    }

    /// Some of the files are there and some are not: each has its own line.
    #[test]
    fn each_file_has_its_own_line() {
        let facts = Facts {
            install_folder: Seen::Present,
            programs: [Seen::Present, Seen::Absent, Seen::NotLookedAt],
            setup_copy: Seen::Absent,
            ..nothing_there()
        };

        let lines = plan(&facts, Choice::StartWithWindows);

        assert_eq!(lines[..2], [APP_ENDS, THEN_RIGHTS]);
        assert!(lines[2].starts_with("3. Check that no CCOmem program in the folder "));
        assert!(lines[3].starts_with(r"4. Use the folder X:\Program Files\CCOmem, which is"));
        assert_eq!(
            lines[4..8],
            [
                r"5. Replace X:\Program Files\CCOmem\ccomem-reader.exe.",
                r"6. Write X:\Program Files\CCOmem\ccomem.exe.",
                concat!(
                    r"7. Write X:\Program Files\CCOmem\ccomemw.exe, or replace it if it is ",
                    "there already (not looked at yet).",
                ),
                r"8. Copy this setup program to X:\Program Files\CCOmem\ccomem-setup.exe.",
            ]
        );
    }

    /// An empty install folder: no program can be running from it, so nothing is checked.
    #[test]
    fn an_empty_folder_needs_no_check() {
        let facts = Facts {
            install_folder: Seen::Present,
            ..nothing_there()
        };

        let lines = plan(&facts, Choice::StartWithWindows);

        assert!(lines[1].starts_with(r"2. Use the folder X:\Program Files\CCOmem, which is"));
        assert_eq!(
            lines[2],
            r"3. Write X:\Program Files\CCOmem\ccomem-reader.exe."
        );
        assert!(lines.iter().all(|line| !line.contains("still running")));
    }

    /// Facts that cannot all be true: a folder that is not there with things in it. What is
    /// said to be in it counts as not there.
    #[test]
    fn a_folder_that_is_absent_holds_nothing() {
        let facts = Facts {
            install_folder: Seen::Absent,
            data_folder: Seen::Absent,
            ..all_there(StartType::Automatic)
        };
        let consistent = Facts {
            programs: [Seen::Absent; 3],
            setup_copy: Seen::Absent,
            reader_folder: Seen::Absent,
            ..facts.clone()
        };

        for choice in [
            Choice::StartWithWindows,
            Choice::StartWhenAsked,
            Choice::NoService,
        ] {
            assert_eq!(plan(&facts, choice), plan(&consistent, choice));
        }
        let lines = plan(&facts, Choice::StartWithWindows);
        assert!(lines.iter().all(|line| !line.contains("Replace")));
        assert!(lines.iter().all(|line| !line.contains("still running")));
        assert!(lines.contains(
            &concat!(
                r"9. Make the folder X:\ProgramData\CCOmem\reader. Only the system and ",
                "administrators can open it.",
            )
            .to_string()
        ));
    }

    #[test]
    fn the_old_start_type_is_named() {
        for (start, named) in [
            (StartType::Automatic, "automatic"),
            (StartType::OnDemand, "on demand"),
            (StartType::Disabled, "disabled"),
            (StartType::Other, "other"),
        ] {
            let changed = plan(&all_there(start), Choice::StartWithWindows);
            assert!(
                changed[11].starts_with(&format!(
                    "12. Change the service CCOmemReader, which is there already (start type: \
                     {named}): shown as "
                )),
                "{:?}",
                changed[11]
            );

            let removed = plan(&all_there(start), Choice::NoService);
            assert!(
                removed[11].starts_with(&format!(
                    "12. Remove the service CCOmemReader, which is there (start type: {named})."
                )),
                "{:?}",
                removed[11]
            );
        }
    }

    /// The settings folder of the person: made when it is not there, and not named as a
    /// step when it is.
    #[test]
    fn a_missing_settings_folder_is_made() {
        let made = plan(&nothing_there(), Choice::StartWhenAsked);
        let there = plan(
            &Facts {
                settings_folder: Seen::Present,
                ..nothing_there()
            },
            Choice::StartWhenAsked,
        );

        assert_eq!(made.len(), there.len() + 1);
        assert!(made[12].starts_with(r"13. Make the folder X:\People\alpha\Local Data\CCOmem "));
        assert!(there[12].starts_with("13. Keep your answer to the notice and "));
    }

    /// The commands in the lines are the ones that the rest of setup writes down.
    #[test]
    fn the_commands_are_the_fixed_ones() {
        let install = FolderPath::new(r"X:\Program Files")
            .expect("a full path")
            .ccomem();

        let auto = plan(&nothing_there(), Choice::StartWithWindows);
        let manual = plan(&nothing_there(), Choice::StartWhenAsked);

        assert!(auto[8].ends_with(&format!(
            ". Its command: {}",
            reader_command(&install, false)
        )));
        assert!(manual[8].ends_with(&format!(
            ". Its command: {}",
            reader_command(&install, true)
        )));
        assert!(auto[9].ends_with(&format!(
            ". Its removal command: {}",
            uninstall_command(&install)
        )));
        assert!(auto[14].ends_with(&format!(". Its command: {}", sign_in_command(&install))));
        let opens = format!(". Its command: {}", start_menu_command(&install));
        assert!(auto[11].ends_with(&opens) && manual[11].ends_with(&opens));
    }

    const EVERY_SEEN: [Seen; 3] = [Seen::NotLookedAt, Seen::Absent, Seen::Present];

    /// Every set of facts that can be made of the kinds of value, with known folders or not.
    fn every_set_of_facts() -> Vec<Facts> {
        let services = [
            ServiceSeen::NotLookedAt,
            ServiceSeen::Absent,
            ServiceSeen::Present(StartType::Automatic),
            ServiceSeen::Present(StartType::OnDemand),
            ServiceSeen::Present(StartType::Disabled),
            ServiceSeen::Present(StartType::Other),
        ];
        let mut all = Vec::new();

        for known in [true, false] {
            for install_folder in EVERY_SEEN {
                for first in EVERY_SEEN {
                    for others in EVERY_SEEN {
                        for setup_copy in EVERY_SEEN {
                            for data_folder in EVERY_SEEN {
                                for reader_folder in EVERY_SEEN {
                                    for settings_folder in EVERY_SEEN {
                                        for service in services {
                                            let base = if known {
                                                nothing_there()
                                            } else {
                                                Facts::not_looked_at()
                                            };
                                            all.push(Facts {
                                                install_folder,
                                                programs: [first, others, others],
                                                setup_copy,
                                                data_folder,
                                                reader_folder,
                                                settings_folder,
                                                service,
                                                ..base
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        all
    }

    /// Whatever the facts are, the plan has the shape of a plan: its lines are numbered from
    /// one with no gap, each is one plain line, the steps come in the order of an install,
    /// and every command has its path in double quotes.
    #[test]
    fn every_plan_has_the_shape_of_a_plan() {
        let all = every_set_of_facts();
        assert_eq!(all.len(), 2 * 3_usize.pow(7) * 6);

        for facts in &all {
            for choice in [
                Choice::StartWithWindows,
                Choice::StartWhenAsked,
                Choice::NoService,
            ] {
                let lines = plan(facts, choice);
                assert!((15..=19).contains(&lines.len()), "{facts:?} {choice:?}");
                // Where no program of CCOmem can be, none has to end.
                let may_run = facts.install_folder != Seen::Absent
                    && facts.programs.iter().any(|seen| *seen != Seen::Absent);
                match may_run {
                    true => assert_eq!(lines[..2], [APP_ENDS, THEN_RIGHTS]),
                    false => assert_eq!(lines[0], RIGHTS),
                }

                let mut steps = Vec::new();
                for (at, line) in lines.iter().enumerate() {
                    let (number, step) = line.split_once(". ").expect("a number and a step");
                    assert_eq!(number, (at + 1).to_string(), "{line:?}");
                    assert!(
                        step.chars()
                            .all(|character| character.is_ascii() && !character.is_control()),
                        "{line:?}"
                    );
                    assert!(!step.contains("  ") && step.trim() == step, "{line:?}");
                    steps.push(step);
                }

                // The order of an install: the folder, the programs, the data, the service,
                // the entry, the search path, and then what is done as the person.
                let at = |start: &str| {
                    steps
                        .iter()
                        .position(|step| step.starts_with(start))
                        .unwrap_or_else(|| panic!("no step {start:?} in {lines:?}"))
                };
                let folder = steps
                    .iter()
                    .position(|step| step.contains("\\CCOmem"))
                    .expect("the install folder");
                let service = steps
                    .iter()
                    .rposition(|step| step.contains("service"))
                    .expect("the service");
                let entry = at("Write the entry \"CCOmem (CCO Memory Service)\"");
                let kept = at("Keep your answer to the notice");
                assert!(folder < service && service < entry && entry < kept);
                assert_eq!(service + 1, entry, "{lines:?}");
                assert_eq!(entry + 1, at("Add the folder "), "{lines:?}");
                assert_eq!(entry + 2, at("Write CCOmem's entry in the Start menu"));

                // A command is the last thing in its line, and its path is in quotes.
                for step in &steps {
                    if let Some((_, command)) = step.split_once("ommand: ") {
                        assert!(command.starts_with('"'), "{step:?}");
                        assert_eq!(command.matches('"').count(), 2, "{step:?}");
                        let (path, words) = command[1..].split_once('"').expect("two quotes");
                        assert!(path.ends_with(".exe"), "{step:?}");
                        assert!(
                            [
                                " service",
                                " service --on-demand",
                                " uninstall",
                                " run",
                                " show"
                            ]
                            .contains(&words),
                            "{step:?}"
                        );
                    } else {
                        assert!(!step.contains(".exe\""), "{step:?}");
                    }
                }

                // The end follows the choice.
                let last = steps.last().expect("a last step");
                let before = steps[steps.len() - 2];
                assert!(last.starts_with("Ask in the last window whether to open CCOmem now"));
                match choice {
                    Choice::StartWithWindows => {
                        assert!(last.contains(" start it with that command "));
                        assert!(before.starts_with("Write the sign-in entry"));
                        assert!(steps[kept].contains("\"start\" = \"windows\""));
                    }
                    Choice::StartWhenAsked | Choice::NoService => {
                        assert!(!last.contains("command"));
                        assert!(before.starts_with("Remove the sign-in entry"));
                        assert!(steps[kept].contains("\"start\" = \"ask\""));
                    }
                }
                assert_eq!(
                    steps[service].contains("Register no service")
                        || steps[service].starts_with("Remove the service"),
                    choice == Choice::NoService,
                    "{lines:?}"
                );
            }
        }
    }

    /// When every fact is known, no line says that something was not looked at; and when
    /// none is known, the lines say so wherever a fact would have mattered.
    #[test]
    fn only_what_was_not_looked_at_says_so() {
        for facts in every_set_of_facts() {
            let unknown = facts.program_folder.is_none()
                || facts.install_folder == Seen::NotLookedAt
                || (facts.install_folder == Seen::Present
                    && (facts.programs.contains(&Seen::NotLookedAt)
                        || facts.setup_copy == Seen::NotLookedAt))
                || facts.data_folder == Seen::NotLookedAt
                || (facts.data_folder == Seen::Present && facts.reader_folder == Seen::NotLookedAt)
                || facts.settings_folder == Seen::NotLookedAt
                || facts.service == ServiceSeen::NotLookedAt;

            let lines = plan(&facts, Choice::StartWithWindows);

            let says_so = lines
                .iter()
                .any(|line| line.contains("(not looked at yet)") || line.contains('<'));
            assert_eq!(says_so, unknown, "{facts:?}");
        }
    }

    /// The service is stopped whenever there is one, or may be one: before anything is replaced,
    /// and after the look at what could end the install.
    #[test]
    fn a_service_that_may_be_there_is_stopped() {
        for facts in every_set_of_facts() {
            let lines = plan(&facts, Choice::StartWhenAsked);

            let all = lines.iter().enumerate();
            let stops: Vec<usize> = all
                .filter(|(_, line)| line.contains("Stop the service CCOmemReader "))
                .map(|(at, _)| at)
                .collect();
            let rights = lines.iter().position(|line| line.contains("Ask Windows"));
            let look = lines
                .iter()
                .position(|line| line.contains(". Check that no "));
            let after = look.or(rights).expect("the rights are in every plan");
            let expected = match facts.service {
                ServiceSeen::Absent => vec![],
                _ => vec![after + 1],
            };
            assert_eq!(stops, expected, "{facts:?}");
        }
    }
}
