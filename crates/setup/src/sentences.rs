//! Every sentence of the setup program that a person can see, apart from the one sentence of
//! each exit status, which is in [`crate::status`].
//!
//! The sentences are fixed. Nothing that was read from a file, the registry, another program
//! or one of Windows' own messages is ever put into one. The only parts that are filled in
//! are the version, the names and sizes of the files that setup carries, the folders that
//! Windows names, also in a command that a person is to type, and a number that Windows or the
//! reader gave for a failure.
//!
//! The tests at the end hold each sentence against its full text, so that no word changes
//! unnoticed.

#![forbid(unsafe_code)]

use ccomem_win_setup::SERVICE_NUMBERS;

// ---- The title bar of every window.

/// The title of every window that setup shows.
pub const WINDOW_TITLE: &str = "CCOmem setup";

// ---- What the words that only print put out.

/// The line that the word `version` prints.
pub fn version_line(version: &str) -> String {
    format!("CCOmem setup {version}")
}

/// The line that the word `payload` prints for one file that setup carries: its name, its
/// size in bytes, and its SHA-256 as 64 digits of base 16.
pub fn carried_line(name: &str, size: usize, sha256: &[u8; 32]) -> String {
    let digits: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{name}: {size} bytes, SHA-256 {digits}")
}

/// A sentence about a failure, with the number that Windows gave for it, or the one that the
/// reader itself ended with.
pub fn with_windows_error(sentence: &str, number: u32) -> String {
    match number.checked_sub(SERVICE_NUMBERS) {
        Some(own @ 1..=0xFFF) => format!("{sentence} The reader itself gave the number {own}."),
        _ => format!("{sentence} Windows gave the error number {number}."),
    }
}

// ---- The install.

/// Said in a plain window when the notice about a person's data cannot be shown.
pub const NOTICE_NOT_SHOWN: &str = "The notice could not be shown, so nothing was installed.";

/// The question of the page with the choices.
pub const HOW_TO_START: &str = "How should CCOmem start?";

/// The question of that page when setup was started with `--no-service`: there is nothing to
/// choose about the start then.
pub const INSTALL_QUESTION: &str = "Install CCOmem on this PC?";

/// The first choice of start. It is the one that is chosen at first for a person who chose
/// none before.
pub const START_WITH_WINDOWS: &str = "Start with Windows";

/// The second choice of start.
pub const START_WHEN_ASKED: &str = "Start when I ask";

/// The line that stands in place of the two choices when setup was started with
/// `--no-service`.
pub const NO_SERVICE_NOTE: &str =
    "The reader is not installed as a service, so Windows asks for permission each time the \
     reader is started.";

/// What the two choices of start mean. It stands below them.
pub const WHAT_THE_CHOICES_MEAN: &str =
    "Start with Windows: CCOmem is there whenever you play. Start when I ask: it runs from the \
     moment you open it in the Start menu until you choose Quit CCOmem.";

/// Stands below that, and alone where there is nothing to choose.
pub const AT_YOUR_OWN_RISK: &str =
    "CCOmem is not made by the makers of the game, and the rules of the game may not allow tools \
     like it. You use it at your own risk.";

/// The button that goes on with the install.
pub const INSTALL_BUTTON: &str = "Install";

/// The button that changes nothing. Every window that asks has it.
pub const CANCEL_BUTTON: &str = "Cancel";

/// The last line of the page with the choices. The programs are not signed, and Windows says so
/// in its own words: who was not told of that says no.
pub const BEFORE_WINDOWS_ASKS: &str =
    "Next, Windows asks whether this app from an unknown publisher may make changes to your \
     device: click Yes there. Nothing on this PC has changed yet.";

/// Said in a window when the person answered Windows' question for permission with no.
pub const NOTHING_INSTALLED: &str = "Nothing was installed.";

/// Said under it after a cancel in the notice.
pub const TO_INSTALL_AGREE: &str = "To install CCOmem, start setup again and click I agree.";

/// Said under it after a cancel on the page with the choices.
pub const TO_INSTALL_PRESS: &str = "To install CCOmem, start setup again and click Install.";

/// Said under it after a no to Windows' question for permission.
pub const TO_INSTALL_ALLOW: &str =
    "To install CCOmem, start setup again and answer Windows' question with Yes.";

/// What the window says that stands there while setup is at work. Windows' question comes in that
/// time, and it can wait behind other windows.
pub const INSTALLING: &str =
    "Installing CCOmem. Windows asks you first: click Yes. If you do not see its question, look \
     for a flashing shield on the taskbar. Then it takes up to a minute.";

/// The same when setup has administrator rights already, so that Windows asks nothing.
pub const INSTALLING_WITH_RIGHTS: &str = "Installing CCOmem. This takes up to a minute.";

/// The large line of the last window of an install.
pub const INSTALLED: &str = "CCOmem is installed.";

/// What stands under it. Setup does not look into the person's own files, so this has to be
/// true for a person who is new to CCOmem and for one whose link from before still stands.
pub const SENT_WHILE_LINKED: &str =
    "Are you new to CCOmem? Then one step is left: open CCOmem and link this PC to your account \
     on the site. Nothing goes there before that. If this PC was linked before, it still is, and \
     Home Assistant stays as you set it up. CCOmem sends only characters that you allowed. You \
     can unlink and delete your data at any time, in your account on the site.";

/// Added to it: nothing of CCOmem is to be seen after an install, so this says where to look.
pub const IN_THE_START_MENU: &str = "You find CCOmem in the Start menu at any time.";

/// Stands first when the reader's service did not start.
pub const RESTART_FOR_THE_READER: &str =
    "CCOmem works only while its game reader runs. Restart this PC: Windows then starts it. If \
     CCOmem still does not find it, start setup once more.";

/// The button of the last window of an install that opens the app's window.
pub const OPEN_BUTTON: &str = "Open CCOmem";

/// The button that closes a window that only tells something.
pub const CLOSE_BUTTON: &str = "Close";

/// Added in the last window of an install when the person's choices could not be kept in
/// their settings. The install itself stands.
pub const CHOICES_NOT_KEPT: &str =
    "Your choices could not be saved on this PC. CCOmem shows you the notice again before it \
     sends anything, unless you agreed to it before.";

/// Added in the last window of an install when CCOmem could not be made to start when the
/// person signs in. The install itself stands.
pub const SIGN_IN_NOT_SET: &str =
    "CCOmem could not be set to start when you sign in to Windows. You can start it yourself.";

/// Added in the last window when the entry that starts CCOmem at sign-in could not be removed.
pub const SIGN_IN_NOT_REMOVED: &str =
    "CCOmem may still start when you sign in to Windows, because its entry among your sign-in \
     programs could not be removed.";

/// Said when a program of CCOmem could not be started from the last window of an install.
pub const APP_NOT_STARTED: &str =
    "CCOmem is installed, but it could not be started now. You can start it yourself.";

/// Added in the last window of an install when setup itself has administrator rights. The
/// app talks to a site and must not have them, so setup does not start it then.
pub const NOT_OPENED_WITH_RIGHTS: &str =
    "Setup was started with administrator rights. CCOmem must not run with them, so setup does \
     not open it.";

/// Said after that.
pub const OPEN_IT_YOURSELF: &str = "Open CCOmem from the Start menu.";

/// Said in its place when the Start menu has no entry for it.
pub const SETUP_CAN_OPEN_IT: &str =
    "Start setup again with an ordinary double-click, not with \"Run as administrator\": then it \
     can open CCOmem.";

/// Added to it. In the person's own folder any program of theirs can put a link that leads
/// somewhere else, so a process with these rights does not write there.
pub const NOTHING_KEPT_WITH_RIGHTS: &str =
    "Setup with administrator rights writes nothing into your own folders, so your answers in \
     this setup were not kept. CCOmem shows you the notice once more, with the question about \
     other players, before it does anything for the first time. If you agreed to it before, that \
     answer still counts.";

/// Added to it for a person who chose "Start with Windows".
pub const STARTS_AT_NEXT_SIGN_IN: &str =
    "CCOmem starts by itself the next time you sign in to Windows, and does nothing before you \
     agreed to the notice.";

/// Added to the sentence of a step that ended after the programs were put in place.
pub const PROGRAMS_ARE_THERE: &str =
    "CCOmem's programs are in the program folder already. Setup can finish only when what \
     stopped it is gone: then start it again. To remove the programs, open Windows' Settings, \
     Apps, Installed apps, and uninstall CCOmem there. If it is not in that list, an \
     administrator can delete the folder %ProgramFiles%\\CCOmem.";

/// Added when a file was not what setup had written. What was there before is back.
pub const A_FILE_WAS_TAKEN: &str =
    "Nothing was changed. A virus scanner may have taken the file away. Restart this PC, then \
     start setup again. If this stays, tell the person who gave you CCOmem what stands here.";

/// Added when setup had to give up before it changed anything, and a restart is likely to help.
pub const RESTART_AND_TRY_AGAIN: &str =
    "Nothing was changed. Restart this PC, then start setup again.";

/// Added when the install folder is none that setup may use.
pub const DELETE_THE_FOLDER_FIRST: &str =
    "Nothing was changed. An administrator has to delete the folder %ProgramFiles%\\CCOmem first. \
     Then start setup again.";

/// Added to the sentence of a step that found a program of CCOmem running, although setup had the
/// one of this Windows account end before.
pub const END_IT_FIRST: &str =
    "CCOmem is still open. Click the small arrow beside the clock, right-click the CCOmem icon \
     and choose Quit CCOmem. Close every console window of CCOmem. If somebody else is signed in \
     to this PC, close it there too, or restart this PC. Then start setup again.";

/// The same when setup itself has administrator rights. Then it ended no CCOmem before.
pub const END_IT_WITHOUT_RIGHTS: &str =
    "CCOmem is still running. Start setup again with an ordinary double-click, not with \"Run as \
     administrator\": then it ends CCOmem by itself. Or open CCOmem and choose Quit CCOmem under \
     Settings.";

/// Added to the sentence of a step that did not come to its end.
pub const NOT_KNOWN_HOW_FAR: &str =
    "How far it came is not known, so CCOmem may be installed in part. Start setup again: it \
     puts every part in place once more.";

// ---- The removal.

/// The question of the window that asks before a removal.
pub const REMOVE_QUESTION: &str = "Remove CCOmem from this PC?";

/// What that window says is removed, and what is not touched.
pub const WHAT_IS_REMOVED: &str =
    "This removes CCOmem and its game reader from this PC. What a site holds is not touched. You \
     delete that in your account on the site, under My data, then Options.";

/// The box of that window. It is not ticked at first.
pub const ALSO_UNLINK_BOX: &str =
    "Also unlink this PC and remove my own CCOmem files and key (this Windows account only)";

/// Said in the place of the box when setup itself has administrator rights.
pub const NO_UNLINK_WITH_RIGHTS: &str =
    "Setup was started with administrator rights, so it does not unlink this PC and leaves \
     your own CCOmem files alone. If you want them removed as well, cancel, and start setup \
     without these rights.";

/// What the window says that stands there while setup removes.
pub const REMOVING: &str =
    "Removing CCOmem. Windows asks you first: click Yes. If you do not see its question, look for \
     a flashing shield on the taskbar. Then it takes up to a minute.";

/// The same when setup has administrator rights already.
pub const REMOVING_WITH_RIGHTS: &str = "Removing CCOmem. This takes up to a minute.";

/// The button that removes. Cancel is the default button of that window.
pub const REMOVE_BUTTON: &str = "Remove";

/// Said in a window when the person answered Windows' question for permission with no.
pub const NOT_REMOVED: &str = "CCOmem was not removed.";

/// Said when the box was ticked and this PC could not be unlinked.
pub const NOT_UNLINKED: &str =
    "This PC could not be unlinked from here. You can unlink it in your account on the site.";

/// Added to a removal that ended early, when this PC was unlinked before that.
pub const ALREADY_UNLINKED: &str =
    "This PC is unlinked already. To send again, you have to link it again.";

/// Added to an install that nothing came of, when a running CCOmem was ended before that and could
/// not be started again. The Start menu may have no entry for that one.
pub const NOT_RUNNING_NOW: &str = "CCOmem is not running now.";

/// The same for a removal that ended early.
pub const OPEN_IT_AGAIN: &str = "CCOmem is not running now. Open it from the Start menu.";

/// Added to the sentence of a removal that did not come to its end.
pub const REMOVED_IN_PART: &str =
    "How far it came is not known, so parts of CCOmem may be gone. To remove the rest, install \
     CCOmem again, and then uninstall it in Windows' Settings, Apps, Installed apps.";

/// Said when the box was ticked and this PC could not be unlinked: the files say which key
/// is CCOmem's, so they stay with it.
pub const OWN_FILES_AND_KEY_LEFT: &str =
    "So that the key is not lost sight of, your own CCOmem files and the key are still on this \
     PC. To remove them, install CCOmem again and remove it with the box ticked.";

/// Said when the box was ticked and some of the person's own files could not be removed.
pub const OWN_FILES_NOT_REMOVED: &str =
    "Some of your own CCOmem files could not be removed from this Windows account.";

/// The large line of the last window of a removal.
pub const REMOVED: &str = "CCOmem is removed from this PC.";

/// What the last window of a removal says is still there.
pub const WHAT_STAYS: &str =
    "What stays: the CCOmem settings and keys of other Windows accounts on this PC, and what a \
     site holds.";

/// Added to it when the box was not ticked.
pub const OWN_FILES_STAY: &str =
    "Your own CCOmem files and key for this Windows account stay as well.";

/// Added to it when the setup program ran from the install folder and so could not remove
/// its own file at once.
pub const SETUP_FILE_GOES_LATER: &str =
    "The setup program's own file is removed the next time this PC restarts.";

/// Added to it when a program could not be removed at once, and goes at the next restart.
pub const IN_USE_GOES_LATER: &str =
    "A CCOmem program that was still running is removed the next time this PC restarts.";

/// Added to it when the folder of the reader could not be removed. It can also be one that
/// setup did not make, so this says what may be in it.
pub const DATA_LEFT: &str =
    "The folder %ProgramData%\\CCOmem could not be removed. What the game reader kept of the \
     characters of every Windows account on this PC may still be in it. Its files there can be \
     opened by administrators and the system only. To be rid of them, an administrator has to \
     delete that folder.";

/// Added to it when the service could not be removed.
pub const SERVICE_LEFT: &str =
    "The game reader could not be removed completely, and Windows may still list it. Restart \
     this PC. If it is still there then, install CCOmem again, and uninstall it once more.";

/// Added to it when what setup wrote about CCOmem for the whole PC could not be removed.
pub const ENTRY_LEFT: &str =
    "Some of CCOmem's entries in Windows could not be removed, for example the one in the Start \
     menu. To remove them, install CCOmem again, and uninstall it once more.";

/// Added to it when the install folder stays.
pub const PROGRAM_FOLDER_LEFT: &str =
    "The folder %ProgramFiles%\\CCOmem is still there, because something in it could \
     not be removed or does not belong to CCOmem. An administrator can delete it.";

/// Said when the removal could not begin.
pub const FOLDERS_NOT_NAMED: &str =
    "Windows did not say where its program folders are, so CCOmem and its game reader were not \
     removed.";

// ---- Raw access.

/// The question of the window that asks before raw access is switched on.
pub const RAW_QUESTION: &str = "Let other programs read the game through CCOmem?";

/// What that window says raw access is.
pub const RAW_WARNING: &str =
    "Every program that you run on this PC can then read what the game knows: your characters, \
     the players around you and the chat you receive. They can only read, and change nothing in \
     the game. CCOmem does not control what such a program keeps or sends. Allow it only if a \
     tool you trust needs it.";

/// The button that switches raw access on. Cancel is the default button of that window.
pub const SWITCH_ON_BUTTON: &str = "Allow it";

/// Said when raw access was switched on.
pub const RAW_IS_ON: &str = "Other programs can now read the game through CCOmem.";

/// What stands below it.
pub const RAW_CAN_GO_OFF: &str =
    "That holds for the programs that you run on this PC. To take it back, open CCOmem and \
     choose Settings.";

/// Said when raw access was switched off.
pub const RAW_IS_OFF: &str = "No other program can read the game itself through CCOmem now.";

/// What stands below it.
pub const RAW_CAN_COME_BACK: &str =
    "A tool that needs this, such as an overlay, shows nothing of the game until you allow it \
     again.";

/// What stands below it when there is no service that could be started again.
pub const RAW_READER_GOES_ON: &str =
    "A game reader that runs already goes on as before. To end it, quit CCOmem and every other \
     program that reads the game through it. It ends one minute later.";

// ---- What Windows itself shows about CCOmem.

/// The name of the reader's service as Windows shows it in its list of services.
pub const SERVICE_DISPLAY_NAME: &str = "CCO Memory Service (reader)";

/// What Windows shows as the description of the reader's service.
pub const SERVICE_DESCRIPTION: &str =
    "Reads this PC's own game characters for CCOmem. Read-only. It has no network code.";

/// The name of CCOmem in Windows' list of installed programs.
pub const INSTALLED_PROGRAM_NAME: &str = "CCOmem (CCO Memory Service)";

/// The publisher that Windows shows beside it.
pub const PUBLISHER: &str = "CCOmem contributors";

// ---- The lines of the word `plan`. `crate::plan` chooses among them and numbers them.

/// What stands in a line of the plan where a fact about this PC was not looked at.
pub const NOT_LOOKED_AT: &str = "(not looked at yet)";

/// What stands for the machine's program folder while Windows was not asked for it.
pub const PROGRAM_FOLDER_NOT_ASKED: &str = "<the machine's program folder>";

/// What stands for the machine's program-data folder while Windows was not asked for it.
pub const PROGRAM_DATA_FOLDER_NOT_ASKED: &str = "<the machine's program data folder>";

/// What stands for the person's local application-data folder while Windows was not asked.
pub const LOCAL_DATA_FOLDER_NOT_ASKED: &str = "<your local application data folder>";

/// A program of CCOmem may be in the install folder, and may be running for the person.
pub fn plan_end_the_app() -> String {
    format!(
        "Have the CCOmem that runs for this Windows account end. Setup starts it again at its \
         end. {PLAN_NOT_WITH_RIGHTS}"
    )
}

/// The first step of an install where no program of CCOmem can be running.
pub const PLAN_ASK_FOR_RIGHTS: &str =
    "Ask Windows for administrator rights, once, unless setup was started with them.";

/// The service is there: it is stopped before its file is replaced.
pub fn plan_stop_service(service: &str) -> String {
    format!(
        "Stop the service {service} if it is running, and wait up to 15 seconds for it to stop."
    )
}

/// The same, when nobody looked whether the service is there.
pub fn plan_stop_service_if_any(service: &str) -> String {
    format!("Stop the service {service} if there is one and it is running {NOT_LOOKED_AT}.")
}

/// The install folder is not there.
pub fn plan_make_install_folder(folder: &str) -> String {
    format!(
        "Make the folder {folder}. Only administrators and the system can change what is in \
         it, and everybody else can read and run it."
    )
}

/// The install folder is there already.
pub fn plan_use_install_folder(folder: &str) -> String {
    format!(
        "Use the folder {folder}, which is there already. It must be a real folder that \
         belongs to administrators, the system or Windows' own installer, or setup stops \
         here. Its access is set again: only administrators and the system can change what \
         is in it."
    )
}

/// The data folder, or the reader's folder in it, is not there.
pub fn plan_make_data_folder(folder: &str) -> String {
    format!("Make the folder {folder}. Only the system and administrators can open it.")
}

/// The data folder, or the reader's folder in it, is there already.
pub fn plan_use_data_folder(folder: &str) -> String {
    format!(
        "Use the folder {folder}, which is there already. It must be a real folder that \
         belongs to administrators or the system, and it must be empty or CCOmem must be \
         installed already, or setup stops here. Its access is set again: only the system \
         and administrators can open it."
    )
}

/// One of those folders, when nobody looked whether it is there.
pub fn plan_make_or_use_folder(folder: &str) -> String {
    format!("Make the folder {folder}, or use it if it is there already {NOT_LOOKED_AT}.")
}

/// The same with administrator rights, before anything is changed.
pub fn plan_check_nothing_runs(folder: &str) -> String {
    format!(
        "Check that no CCOmem program in the folder {folder} is still running except the reader. \
         If one is, stop there and change nothing."
    )
}

/// A program file that is not there.
pub fn plan_write_file(file: &str) -> String {
    format!("Write {file}.")
}

/// A program file that is there already.
pub fn plan_replace_file(file: &str) -> String {
    format!("Replace {file}.")
}

/// A program file of which nobody looked whether it is there.
pub fn plan_write_or_replace_file(file: &str) -> String {
    format!("Write {file}, or replace it if it is there already {NOT_LOOKED_AT}.")
}

/// The copy of setup itself, when none is there.
pub fn plan_copy_setup(file: &str) -> String {
    format!("Copy this setup program to {file}.")
}

/// The copy of setup itself, when one is there already.
pub fn plan_replace_setup(file: &str) -> String {
    format!("Replace {file} with this setup program, unless that is the one that is running.")
}

/// The copy of setup itself, when nobody looked whether one is there.
pub fn plan_copy_or_replace_setup(file: &str) -> String {
    format!("Copy this setup program to {file}, or replace the one that is there {NOT_LOOKED_AT}.")
}

/// The start type of a service that Windows starts by itself.
pub const START_AUTOMATIC: &str = "automatic";

/// The start type of a service that is started when a program asks for it.
pub const START_ON_DEMAND: &str = "on demand";

/// The start type of a service that is switched off.
pub const START_DISABLED: &str = "disabled";

/// A start type that is none of the three.
pub const START_OTHER: &str = "other";

/// Said of a service that Windows starts by itself: setup starts it as well.
pub const PLAN_STARTED_AT_ONCE: &str = "started at once";

/// Said of a service that is started when a program asks for it.
pub const PLAN_NOT_STARTED_NOW: &str = "not started now";

/// The end of each line that registers or changes the service. The command is the last
/// thing in the line, so that nothing after it can be taken for a part of it.
fn service_as(start: &str, then: &str, command: &str) -> String {
    format!(
        "shown as \"{SERVICE_DISPLAY_NAME}\", start type {start}, {then}. Its command: {command}"
    )
}

/// The service is not there.
pub fn plan_register_service(service: &str, start: &str, then: &str, command: &str) -> String {
    format!(
        "Register the service {service}: {}",
        service_as(start, then, command)
    )
}

/// The service is there already, with a start type.
pub fn plan_change_service(
    service: &str,
    old_start: &str,
    start: &str,
    then: &str,
    command: &str,
) -> String {
    format!(
        "Change the service {service}, which is there already (start type: {old_start}): {}",
        service_as(start, then, command)
    )
}

/// Nobody looked whether the service is there.
pub fn plan_register_or_change_service(
    service: &str,
    start: &str,
    then: &str,
    command: &str,
) -> String {
    format!(
        "Register the service {service}, or change it if it is there already {NOT_LOOKED_AT}: {}",
        service_as(start, then, command)
    )
}

/// What having no service means. It ends each of the three lines below.
pub const PLAN_WINDOWS_ASKS_EACH_TIME: &str =
    "Windows then asks for permission each time the reader is started.";

/// No service is wanted, and none is there.
pub fn plan_no_service() -> String {
    format!("Register no service. {PLAN_WINDOWS_ASKS_EACH_TIME}")
}

/// No service is wanted, and one is there.
pub fn plan_remove_service(service: &str, old_start: &str) -> String {
    format!(
        "Remove the service {service}, which is there (start type: {old_start}). \
         {PLAN_WINDOWS_ASKS_EACH_TIME}"
    )
}

/// No service is wanted, and nobody looked whether one is there.
pub fn plan_remove_service_if_any(service: &str) -> String {
    format!(
        "Register no service, and remove the service {service} if there is one \
         {NOT_LOOKED_AT}. {PLAN_WINDOWS_ASKS_EACH_TIME}"
    )
}

/// The entry in Windows' list of installed programs. The command is the last thing in the
/// line.
pub fn plan_write_entry(command: &str) -> String {
    format!(
        "Write the entry \"{INSTALLED_PROGRAM_NAME}\" for Windows' list of installed programs. \
         Its removal command: {command}"
    )
}

/// The folder of the programs in the machine's search path.
pub fn plan_add_to_search_path(folder: &str) -> String {
    format!(
        "Add the folder {folder} to the machine's search path, unless it is in it already. So a \
         console window that is opened from the Start menu after that finds ccomem by its name."
    )
}

/// The entry in the Start menu. The command is the last thing in the line.
pub fn plan_write_start_entry(file: &str, command: &str) -> String {
    format!(
        "Write CCOmem's entry in the Start menu, {file}. Only administrators can change it. Its \
         command: {command}"
    )
}

/// The folder of the person's own settings is not there.
pub fn plan_make_settings_folder(folder: &str) -> String {
    format!("Make the folder {folder} for your own CCOmem settings. {PLAN_NOT_WITH_RIGHTS}")
}

/// Nobody looked whether the folder of the person's own settings is there.
pub fn plan_make_settings_folder_if_missing(folder: &str) -> String {
    format!(
        "Make the folder {folder} for your own CCOmem settings, if it is not there \
         {NOT_LOOKED_AT}. {PLAN_NOT_WITH_RIGHTS}"
    )
}

/// Said of the person's own settings and the folder for them.
pub const PLAN_NOT_WITH_RIGHTS: &str =
    "If setup was started with administrator rights, it leaves that out.";

/// The person's settings: their answer to the notice, and the word for their choice of start.
pub fn plan_keep_choices(key: &str, word: &str, file: &str) -> String {
    format!(
        "Keep your answer to the notice and \"{key}\" = \"{word}\" in {file}. {PLAN_NOT_WITH_RIGHTS}"
    )
}

/// CCOmem starts when the person signs in. The command is the last thing in the line.
pub fn plan_write_sign_in_entry(entry: &str, command: &str) -> String {
    format!("Write the sign-in entry {entry} for your Windows account. Its command: {command}")
}

/// The last line of every plan: nothing is opened without being asked for.
pub fn plan_ask_to_open() -> String {
    format!("Ask in the last window whether to open CCOmem now. {PLAN_NOT_WITH_RIGHTS}")
}

/// The same after the line of the sign-in entry.
pub fn plan_ask_to_open_or_start() -> String {
    format!(
        "Ask in the last window whether to open CCOmem now, and start it with that command when \
         you only close the window. {PLAN_NOT_WITH_RIGHTS}"
    )
}

/// CCOmem does not start when the person signs in.
pub fn plan_remove_sign_in_entry(entry: &str) -> String {
    format!("Remove the sign-in entry {entry} of your Windows account, if there is one.")
}

/// One line of the plan with its number in front.
pub fn numbered(number: usize, line: &str) -> String {
    format!("{number}. {line}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Status;

    #[test]
    fn the_printed_lines() {
        assert_eq!(version_line("0.1.0"), "CCOmem setup 0.1.0");
        assert_eq!(version_line("12.34.56"), "CCOmem setup 12.34.56");

        let mut hash = [0_u8; 32];
        for (at, byte) in hash.iter_mut().enumerate() {
            *byte = (at * 8 + 1) as u8;
        }
        let first_half = "01091119212931394149515961697179";
        let second_half = "81899199a1a9b1b9c1c9d1d9e1e9f1f9";
        assert_eq!(
            carried_line("ccomem.exe", 1_048_576, &hash),
            format!("ccomem.exe: 1048576 bytes, SHA-256 {first_half}{second_half}")
        );
        assert_eq!(
            carried_line("ccomemw.exe", 0, &[0; 32]),
            format!("ccomemw.exe: 0 bytes, SHA-256 {}", "0".repeat(64))
        );
        assert_eq!(
            carried_line("ccomem-reader.exe", 2, &[0xff; 32]),
            format!("ccomem-reader.exe: 2 bytes, SHA-256 {}", "f".repeat(64))
        );
    }

    #[test]
    fn a_failure_can_add_the_number_of_windows() {
        assert_eq!(
            with_windows_error("The game reader could not be stopped.", 5),
            "The game reader could not be stopped. Windows gave the error number 5."
        );
        assert_eq!(
            with_windows_error("Not everything could be removed.", u32::MAX),
            "Not everything could be removed. Windows gave the error number 4294967295."
        );
        // The reader's own numbers, and the ones beside them.
        for (number, said) in [
            (0xF000, "Windows gave the error number 61440."),
            (0xF001, "The reader itself gave the number 1."),
            (0xF004, "The reader itself gave the number 4."),
            (0xFFFF, "The reader itself gave the number 4095."),
            (0x1_0000, "Windows gave the error number 65536."),
        ] {
            assert_eq!(
                with_windows_error("It failed.", number),
                format!("It failed. {said}")
            );
        }
    }

    /// Every fixed sentence of the windows, with its full text.
    const OF_THE_WINDOWS: [(&str, &str); 76] = [
        (WINDOW_TITLE, "CCOmem setup"),
        (
            NOTICE_NOT_SHOWN,
            "The notice could not be shown, so nothing was installed.",
        ),
        (HOW_TO_START, "How should CCOmem start?"),
        (INSTALL_QUESTION, "Install CCOmem on this PC?"),
        (START_WITH_WINDOWS, "Start with Windows"),
        (START_WHEN_ASKED, "Start when I ask"),
        (
            NO_SERVICE_NOTE,
            "The reader is not installed as a service, so Windows asks for permission each \
             time the reader is started.",
        ),
        (
            WHAT_THE_CHOICES_MEAN,
            "Start with Windows: CCOmem is there whenever you play. Start when I ask: it runs \
             from the moment you open it in the Start menu until you choose Quit CCOmem.",
        ),
        (
            AT_YOUR_OWN_RISK,
            "CCOmem is not made by the makers of the game, and the rules of the game may not \
             allow tools like it. You use it at your own risk.",
        ),
        (INSTALL_BUTTON, "Install"),
        (CANCEL_BUTTON, "Cancel"),
        (
            BEFORE_WINDOWS_ASKS,
            "Next, Windows asks whether this app from an unknown publisher may make changes to \
             your device: click Yes there. Nothing on this PC has changed yet.",
        ),
        (NOTHING_INSTALLED, "Nothing was installed."),
        (INSTALLED, "CCOmem is installed."),
        (
            TO_INSTALL_AGREE,
            "To install CCOmem, start setup again and click I agree.",
        ),
        (
            TO_INSTALL_PRESS,
            "To install CCOmem, start setup again and click Install.",
        ),
        (
            TO_INSTALL_ALLOW,
            "To install CCOmem, start setup again and answer Windows' question with Yes.",
        ),
        (
            INSTALLING,
            "Installing CCOmem. Windows asks you first: click Yes. If you do not see its \
             question, look for a flashing shield on the taskbar. Then it takes up to a minute.",
        ),
        (
            INSTALLING_WITH_RIGHTS,
            "Installing CCOmem. This takes up to a minute.",
        ),
        (
            SENT_WHILE_LINKED,
            "Are you new to CCOmem? Then one step is left: open CCOmem and link this PC to your \
             account on the site. Nothing goes there before that. If this PC was linked before, \
             it still is, and Home Assistant stays as you set it up. CCOmem sends only \
             characters that you allowed. You can unlink and delete your data at any time, in \
             your account on the site.",
        ),
        (
            IN_THE_START_MENU,
            "You find CCOmem in the Start menu at any time.",
        ),
        (
            RESTART_FOR_THE_READER,
            "CCOmem works only while its game reader runs. Restart this PC: Windows then starts \
             it. If CCOmem still does not find it, start setup once more.",
        ),
        (OPEN_BUTTON, "Open CCOmem"),
        (CLOSE_BUTTON, "Close"),
        (
            CHOICES_NOT_KEPT,
            "Your choices could not be saved on this PC. CCOmem shows you the notice again \
             before it sends anything, unless you agreed to it before.",
        ),
        (
            SIGN_IN_NOT_SET,
            "CCOmem could not be set to start when you sign in to Windows. You can start it \
             yourself.",
        ),
        (
            SIGN_IN_NOT_REMOVED,
            "CCOmem may still start when you sign in to Windows, because its entry among your \
             sign-in programs could not be removed.",
        ),
        (
            APP_NOT_STARTED,
            "CCOmem is installed, but it could not be started now. You can start it yourself.",
        ),
        (
            NOT_OPENED_WITH_RIGHTS,
            "Setup was started with administrator rights. CCOmem must not run with them, so \
             setup does not open it.",
        ),
        (OPEN_IT_YOURSELF, "Open CCOmem from the Start menu."),
        (
            SETUP_CAN_OPEN_IT,
            "Start setup again with an ordinary double-click, not with \"Run as administrator\": \
             then it can open CCOmem.",
        ),
        (
            NOTHING_KEPT_WITH_RIGHTS,
            "Setup with administrator rights writes nothing into your own folders, so your \
             answers in this setup were not kept. CCOmem shows you the notice once more, with the \
             question about other players, before it does anything for the first time. If you \
             agreed to it before, that answer still counts.",
        ),
        (
            STARTS_AT_NEXT_SIGN_IN,
            "CCOmem starts by itself the next time you sign in to Windows, and does nothing \
             before you agreed to the notice.",
        ),
        (
            PROGRAMS_ARE_THERE,
            "CCOmem's programs are in the program folder already. Setup can finish only when \
             what stopped it is gone: then start it again. To remove the programs, open Windows' \
             Settings, Apps, Installed apps, and uninstall CCOmem there. If it is not in that \
             list, an administrator can delete the folder %ProgramFiles%\\CCOmem.",
        ),
        (
            A_FILE_WAS_TAKEN,
            "Nothing was changed. A virus scanner may have taken the file away. Restart this PC, \
             then start setup again. If this stays, tell the person who gave you CCOmem what \
             stands here.",
        ),
        (
            RESTART_AND_TRY_AGAIN,
            "Nothing was changed. Restart this PC, then start setup again.",
        ),
        (
            DELETE_THE_FOLDER_FIRST,
            "Nothing was changed. An administrator has to delete the folder \
             %ProgramFiles%\\CCOmem first. Then start setup again.",
        ),
        (
            END_IT_FIRST,
            "CCOmem is still open. Click the small arrow beside the clock, right-click the CCOmem \
             icon and choose Quit CCOmem. Close every console window of CCOmem. If somebody else \
             is signed in to this PC, close it there too, or restart this PC. Then start setup \
             again.",
        ),
        (
            END_IT_WITHOUT_RIGHTS,
            "CCOmem is still running. Start setup again with an ordinary double-click, not with \
             \"Run as administrator\": then it ends CCOmem by itself. Or open CCOmem and choose \
             Quit CCOmem under Settings.",
        ),
        (
            NOT_KNOWN_HOW_FAR,
            "How far it came is not known, so CCOmem may be installed in part. Start setup \
             again: it puts every part in place once more.",
        ),
        (REMOVE_QUESTION, "Remove CCOmem from this PC?"),
        (
            WHAT_IS_REMOVED,
            "This removes CCOmem and its game reader from this PC. What a site holds is not \
             touched. You delete that in your account on the site, under My data, then Options.",
        ),
        (
            REMOVING,
            "Removing CCOmem. Windows asks you first: click Yes. If you do not see its \
             question, look for a flashing shield on the taskbar. Then it takes up to a minute.",
        ),
        (
            REMOVING_WITH_RIGHTS,
            "Removing CCOmem. This takes up to a minute.",
        ),
        (
            ALSO_UNLINK_BOX,
            "Also unlink this PC and remove my own CCOmem files and key (this Windows account \
             only)",
        ),
        (
            NO_UNLINK_WITH_RIGHTS,
            "Setup was started with administrator rights, so it does not unlink this PC and \
             leaves your own CCOmem files alone. If you want them removed as well, cancel, \
             and start setup without these rights.",
        ),
        (REMOVE_BUTTON, "Remove"),
        (NOT_REMOVED, "CCOmem was not removed."),
        (
            NOT_UNLINKED,
            "This PC could not be unlinked from here. You can unlink it in your account on \
             the site.",
        ),
        (
            ALREADY_UNLINKED,
            "This PC is unlinked already. To send again, you have to link it again.",
        ),
        (
            REMOVED_IN_PART,
            "How far it came is not known, so parts of CCOmem may be gone. To remove the rest, \
             install CCOmem again, and then uninstall it in Windows' Settings, Apps, Installed \
             apps.",
        ),
        (NOT_RUNNING_NOW, "CCOmem is not running now."),
        (
            OPEN_IT_AGAIN,
            "CCOmem is not running now. Open it from the Start menu.",
        ),
        (
            OWN_FILES_AND_KEY_LEFT,
            "So that the key is not lost sight of, your own CCOmem files and the key are \
             still on this PC. To remove them, install CCOmem again and remove it with the \
             box ticked.",
        ),
        (
            OWN_FILES_NOT_REMOVED,
            "Some of your own CCOmem files could not be removed from this Windows account.",
        ),
        (REMOVED, "CCOmem is removed from this PC."),
        (
            WHAT_STAYS,
            "What stays: the CCOmem settings and keys of other Windows accounts on this PC, and \
             what a site holds.",
        ),
        (
            OWN_FILES_STAY,
            "Your own CCOmem files and key for this Windows account stay as well.",
        ),
        (
            SETUP_FILE_GOES_LATER,
            "The setup program's own file is removed the next time this PC restarts.",
        ),
        (
            IN_USE_GOES_LATER,
            "A CCOmem program that was still running is removed the next time this PC \
             restarts.",
        ),
        (
            DATA_LEFT,
            "The folder %ProgramData%\\CCOmem could not be removed. What the game reader kept \
             of the characters of every Windows account on this PC may still be in it. Its files \
             there can be opened by administrators and the system only. To be rid of them, an \
             administrator has to delete that folder.",
        ),
        (
            SERVICE_LEFT,
            "The game reader could not be removed completely, and Windows may still list it. \
             Restart this PC. If it is still there then, install CCOmem again, and uninstall it \
             once more.",
        ),
        (
            ENTRY_LEFT,
            "Some of CCOmem's entries in Windows could not be removed, for example the one in \
             the Start menu. To remove them, install CCOmem again, and uninstall it once more.",
        ),
        (
            PROGRAM_FOLDER_LEFT,
            "The folder %ProgramFiles%\\CCOmem is still there, because something in it \
             could not be removed or does not belong to CCOmem. An administrator can \
             delete it.",
        ),
        (
            FOLDERS_NOT_NAMED,
            "Windows did not say where its program folders are, so CCOmem and its game reader \
             were not removed.",
        ),
        (
            RAW_QUESTION,
            "Let other programs read the game through CCOmem?",
        ),
        (
            RAW_WARNING,
            "Every program that you run on this PC can then read what the game knows: your \
             characters, the players around you and the chat you receive. They can only read, \
             and change nothing in the game. CCOmem does not control what such a program keeps \
             or sends. Allow it only if a tool you trust needs it.",
        ),
        (SWITCH_ON_BUTTON, "Allow it"),
        (
            RAW_IS_ON,
            "Other programs can now read the game through CCOmem.",
        ),
        (
            RAW_CAN_GO_OFF,
            "That holds for the programs that you run on this PC. To take it back, open CCOmem \
             and choose Settings.",
        ),
        (
            RAW_IS_OFF,
            "No other program can read the game itself through CCOmem now.",
        ),
        (
            RAW_CAN_COME_BACK,
            "A tool that needs this, such as an overlay, shows nothing of the game until you \
             allow it again.",
        ),
        (
            RAW_READER_GOES_ON,
            "A game reader that runs already goes on as before. To end it, quit CCOmem and every \
             other program that reads the game through it. It ends one minute later.",
        ),
        (SERVICE_DISPLAY_NAME, "CCO Memory Service (reader)"),
        (
            SERVICE_DESCRIPTION,
            "Reads this PC's own game characters for CCOmem. Read-only. It has no network code.",
        ),
        (INSTALLED_PROGRAM_NAME, "CCOmem (CCO Memory Service)"),
    ];

    #[test]
    fn the_sentences_of_the_windows() {
        for (sentence, text) in OF_THE_WINDOWS {
            assert_eq!(sentence, text);
        }
        assert_eq!(PUBLISHER, "CCOmem contributors");
    }

    /// Every line that the plan can have, made with made-up parts, with its full text.
    fn of_the_plan() -> Vec<(String, &'static str)> {
        vec![
            (
                PLAN_ASK_FOR_RIGHTS.to_string(),
                "Ask Windows for administrator rights, once, unless setup was started with them.",
            ),
            (
                plan_stop_service("Alpha"),
                "Stop the service Alpha if it is running, and wait up to 15 seconds for it to \
                 stop.",
            ),
            (
                plan_stop_service_if_any("Alpha"),
                "Stop the service Alpha if there is one and it is running (not looked at yet).",
            ),
            (
                plan_make_install_folder("X:\\Bravo"),
                "Make the folder X:\\Bravo. Only administrators and the system can change what \
                 is in it, and everybody else can read and run it.",
            ),
            (
                plan_use_install_folder("X:\\Bravo"),
                "Use the folder X:\\Bravo, which is there already. It must be a real folder \
                 that belongs to administrators, the system or Windows' own installer, or \
                 setup stops here. Its access is set again: only administrators and the system \
                 can change what is in it.",
            ),
            (
                plan_make_data_folder("X:\\Bravo"),
                "Make the folder X:\\Bravo. Only the system and administrators can open it.",
            ),
            (
                plan_use_data_folder("X:\\Bravo"),
                "Use the folder X:\\Bravo, which is there already. It must be a real folder \
                 that belongs to administrators or the system, and it must be empty or CCOmem \
                 must be installed already, or setup stops here. Its access is set again: only \
                 the system and administrators can open it.",
            ),
            (
                plan_make_or_use_folder("X:\\Bravo"),
                "Make the folder X:\\Bravo, or use it if it is there already (not looked at \
                 yet).",
            ),
            (
                plan_end_the_app(),
                "Have the CCOmem that runs for this Windows account end. Setup starts it again \
                 at its end. If setup was started with administrator rights, it leaves that out.",
            ),
            (
                plan_check_nothing_runs("X:\\Bravo"),
                "Check that no CCOmem program in the folder X:\\Bravo is still running except \
                 the reader. If one is, stop there and change nothing.",
            ),
            (
                plan_write_file("X:\\Bravo\\a.exe"),
                "Write X:\\Bravo\\a.exe.",
            ),
            (
                plan_replace_file("X:\\Bravo\\a.exe"),
                "Replace X:\\Bravo\\a.exe.",
            ),
            (
                plan_write_or_replace_file("X:\\Bravo\\a.exe"),
                "Write X:\\Bravo\\a.exe, or replace it if it is there already (not looked at \
                 yet).",
            ),
            (
                plan_copy_setup("X:\\Bravo\\a.exe"),
                "Copy this setup program to X:\\Bravo\\a.exe.",
            ),
            (
                plan_replace_setup("X:\\Bravo\\a.exe"),
                "Replace X:\\Bravo\\a.exe with this setup program, unless that is the one that \
                 is running.",
            ),
            (
                plan_copy_or_replace_setup("X:\\Bravo\\a.exe"),
                "Copy this setup program to X:\\Bravo\\a.exe, or replace the one that is there \
                 (not looked at yet).",
            ),
            (
                plan_register_service("Alpha", "automatic", "started at once", "COMMAND"),
                "Register the service Alpha: shown as \"CCO Memory Service (reader)\", start \
                 type automatic, started at once. Its command: COMMAND",
            ),
            (
                plan_change_service(
                    "Alpha",
                    "disabled",
                    "on demand",
                    "not started now",
                    "COMMAND",
                ),
                "Change the service Alpha, which is there already (start type: disabled): shown \
                 as \"CCO Memory Service (reader)\", start type on demand, not started now. Its \
                 command: COMMAND",
            ),
            (
                plan_register_or_change_service("Alpha", "automatic", "started at once", "COMMAND"),
                "Register the service Alpha, or change it if it is there already (not looked at \
                 yet): shown as \"CCO Memory Service (reader)\", start type automatic, started \
                 at once. Its command: COMMAND",
            ),
            (
                plan_no_service(),
                "Register no service. Windows then asks for permission each time the reader is \
                 started.",
            ),
            (
                plan_remove_service("Alpha", "automatic"),
                "Remove the service Alpha, which is there (start type: automatic). Windows then \
                 asks for permission each time the reader is started.",
            ),
            (
                plan_remove_service_if_any("Alpha"),
                "Register no service, and remove the service Alpha if there is one (not looked \
                 at yet). Windows then asks for permission each time the reader is started.",
            ),
            (
                plan_write_entry("COMMAND"),
                "Write the entry \"CCOmem (CCO Memory Service)\" for Windows' list of installed \
                 programs. Its removal command: COMMAND",
            ),
            (
                plan_add_to_search_path("X:\\Alpha"),
                "Add the folder X:\\Alpha to the machine's search path, unless it is in it \
                 already. So a console window that is opened from the Start menu after that \
                 finds ccomem by its name.",
            ),
            (
                plan_write_start_entry("X:\\Alpha.lnk", "COMMAND"),
                "Write CCOmem's entry in the Start menu, X:\\Alpha.lnk. Only administrators can \
                 change it. Its command: COMMAND",
            ),
            (
                plan_make_settings_folder("X:\\Bravo"),
                "Make the folder X:\\Bravo for your own CCOmem settings. If setup was started \
                 with administrator rights, it leaves that out.",
            ),
            (
                plan_make_settings_folder_if_missing("X:\\Bravo"),
                "Make the folder X:\\Bravo for your own CCOmem settings, if it is not there \
                 (not looked at yet). If setup was started with administrator rights, it \
                 leaves that out.",
            ),
            (
                plan_keep_choices("key", "word", "X:\\Bravo\\a.json"),
                "Keep your answer to the notice and \"key\" = \"word\" in X:\\Bravo\\a.json. If \
                 setup was started with administrator rights, it leaves that out.",
            ),
            (
                plan_write_sign_in_entry("Alpha", "COMMAND"),
                "Write the sign-in entry Alpha for your Windows account. Its command: COMMAND",
            ),
            (
                plan_ask_to_open(),
                "Ask in the last window whether to open CCOmem now. If setup was started with \
                 administrator rights, it leaves that out.",
            ),
            (
                plan_ask_to_open_or_start(),
                "Ask in the last window whether to open CCOmem now, and start it with that \
                 command when you only close the window. If setup was started with administrator \
                 rights, it leaves that out.",
            ),
            (
                plan_remove_sign_in_entry("Alpha"),
                "Remove the sign-in entry Alpha of your Windows account, if there is one.",
            ),
        ]
    }

    #[test]
    fn the_lines_of_the_plan() {
        for (line, text) in of_the_plan() {
            assert_eq!(line, text);
        }
    }

    #[test]
    fn the_small_words_of_the_plan() {
        assert_eq!(NOT_LOOKED_AT, "(not looked at yet)");
        assert_eq!(PROGRAM_FOLDER_NOT_ASKED, "<the machine's program folder>");
        assert_eq!(
            PROGRAM_DATA_FOLDER_NOT_ASKED,
            "<the machine's program data folder>"
        );
        assert_eq!(
            LOCAL_DATA_FOLDER_NOT_ASKED,
            "<your local application data folder>"
        );
        assert_eq!(START_AUTOMATIC, "automatic");
        assert_eq!(START_ON_DEMAND, "on demand");
        assert_eq!(START_DISABLED, "disabled");
        assert_eq!(START_OTHER, "other");
        assert_eq!(PLAN_STARTED_AT_ONCE, "started at once");
        assert_eq!(PLAN_NOT_STARTED_NOW, "not started now");
        assert_eq!(
            PLAN_WINDOWS_ASKS_EACH_TIME,
            "Windows then asks for permission each time the reader is started."
        );
        assert_eq!(numbered(1, "Do this."), "1. Do this.");
        assert_eq!(numbered(14, "Do that."), "14. Do that.");
    }

    /// Every sentence of this module and of the exit statuses, as a person would see it.
    fn every_sentence() -> Vec<String> {
        let mut all: Vec<String> = OF_THE_WINDOWS
            .iter()
            .map(|(sentence, _)| sentence.to_string())
            .collect();
        all.extend(of_the_plan().into_iter().map(|(line, _)| line));
        all.extend(
            Status::ALL
                .iter()
                .map(|status| status.sentence().to_string()),
        );
        all.push(PUBLISHER.to_string());
        all.push(version_line("0.1.0"));
        all.push(carried_line("ccomem.exe", 2, &[0; 32]));
        all.push(with_windows_error(Status::NotAllRemoved.sentence(), 5));
        all
    }

    /// No sentence uses a word of the trade where a plain one does.
    #[test]
    fn no_sentence_has_jargon() {
        let jargon = [
            "elevat",
            "uac",
            "privilege",
            "registry",
            "token",
            "reboot",
            "daemon",
            "directory",
            "executable",
            "binary",
            "hash",
        ];

        for sentence in every_sentence() {
            let lower = sentence.to_lowercase();
            for word in jargon {
                assert!(!lower.contains(word), "{word:?} in {sentence:?}");
            }
        }
    }

    /// Every sentence is plain text: letters of the English keyboard only, on one line,
    /// with no blank doubled, and none at its start or end.
    #[test]
    fn every_sentence_is_plain_text() {
        for sentence in every_sentence() {
            assert!(!sentence.is_empty());
            assert!(
                sentence
                    .chars()
                    .all(|character| character.is_ascii() && !character.is_ascii_control()),
                "{sentence:?}"
            );
            assert!(!sentence.contains("  "), "{sentence:?}");
            assert_eq!(sentence.trim(), sentence, "{sentence:?}");
        }
    }

    /// In the words of a button, a choice or a box, Windows takes an `&` as the mark of a key.
    #[test]
    fn no_sentence_has_the_mark_of_a_key() {
        for sentence in every_sentence() {
            assert!(!sentence.contains('&'), "{sentence:?}");
        }
    }

    /// No sentence says "he" or "she" of a person, and none talks of hiding anything.
    #[test]
    fn people_are_they() {
        for sentence in every_sentence() {
            let lower = sentence.to_lowercase();
            let words: Vec<&str> = lower
                .split(|character: char| !character.is_ascii_alphabetic())
                .collect();
            for word in ["he", "she", "his", "her", "him", "hide", "hidden", "bypass"] {
                assert!(!words.contains(&word), "{word:?} in {sentence:?}");
            }
        }
    }

    /// No two of the fixed sentences are the same text, so each says one thing.
    #[test]
    fn no_two_sentences_are_the_same() {
        let all = every_sentence();
        for (at, sentence) in all.iter().enumerate() {
            for other in all.iter().take(at) {
                assert_ne!(sentence, other);
            }
        }
    }
}
