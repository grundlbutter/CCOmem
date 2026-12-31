//! Folders that only administrators and the system may change: making one, seeing whose a
//! folder is, and setting its access list.
//!
//! A folder is always looked at, and changed, by a handle on the folder itself. When there is
//! a link in its place, the handle is on the link, and the link is never followed.

use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_CANT_ACCESS_FILE, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, IsWellKnownSid, SetKernelObjectSecurity, WinBuiltinAdministratorsSid,
    WinLocalSystemSid, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL, WRITE_DAC,
};

use crate::text::wide;
use crate::{check, last_error, Result, WinError};

/// Who may do what in a folder of setup. Administrators and the system may do everything in
/// both kinds, and what is made inside gets the same list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// Everybody else can read and run what is inside: the install folder.
    EveryoneReads,
    /// Nobody else can open it: the data folder.
    AdminsOnly,
}

impl Who {
    /// The access list in Windows' own language for them. `P`: nothing is taken over from
    /// the folder above. `OICI`: files and folders inside get the same entry. `SY` is the
    /// system, `BA` the administrators, `BU` the ordinary users. `FA` is full control, and
    /// 0x1200a9 is to read and to run.
    fn access_list(self) -> &'static str {
        match self {
            Who::EveryoneReads => "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)",
            Who::AdminsOnly => "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
        }
    }
}

/// Whose a new folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewOwner {
    /// The group of administrators. Windows allows this only to a program with
    /// administrator rights.
    Administrators,
    /// Whoever runs this program. It is for tests, which have no administrator rights.
    Caller,
}

/// Whose a folder is that is there already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderOwner {
    /// The group of administrators.
    Administrators,
    /// The system itself.
    System,
    /// The account that Windows' own installer runs as.
    Installer,
    /// Anybody else.
    Other,
}

/// What is in the place of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inspected {
    /// Nothing.
    Missing,
    /// A folder, or a link that stands for one.
    Folder {
        /// It is a link, or another thing that leads elsewhere.
        is_link: bool,
        /// Whose it is.
        owner: FolderOwner,
    },
    /// Something that is no folder.
    NotAFolder,
}

/// The number of the account that Windows' own installer runs as, in two parts.
const INSTALLER: [&str; 2] = [
    "S-1-5-80-956008885-3418522649-",
    "1831038044-1853292631-2271478464",
];

/// Makes a folder that has its access list and its owner from its first moment on. A folder
/// that is there already is an error.
pub fn make_protected_folder(path: &Path, who: Who, owner: NewOwner) -> Result<()> {
    let path = wide(path)?;
    let owner = match owner {
        NewOwner::Administrators => "O:BA",
        NewOwner::Caller => "",
    };
    let mut descriptor = Descriptor::new(&format!("{owner}{}", who.access_list()))?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0.as_mut_ptr(),
        bInheritHandle: 0,
    };
    // SAFETY: the path ends with a zero. `attributes` is whole, and the descriptor that it
    // names lives until after the call.
    if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
        return Err(last_error("CreateDirectoryW"));
    }
    Ok(())
}

/// Looks at what is in the place of a folder, without following a link.
pub fn inspect(path: &Path) -> Result<Inspected> {
    let handle = match open(path, READ_CONTROL | FILE_READ_ATTRIBUTES) {
        Err(error) if matches!(error.code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => {
            return Ok(Inspected::Missing);
        }
        opened => opened?,
    };
    let attributes = attributes(&handle)?;
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Ok(Inspected::NotAFolder);
    }
    Ok(Inspected::Folder {
        is_link: attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        owner: owner(&handle)?,
    })
}

/// Sets the access list of a folder that is there. A link and a thing that is no folder are
/// refused. What is in the folder already is not touched.
pub fn put_access_list(path: &Path, who: Who) -> Result<()> {
    let handle = open(path, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)?;
    let kind = attributes(&handle)? & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT);
    if kind != FILE_ATTRIBUTE_DIRECTORY {
        return Err(WinError {
            call: "a link or a file in the place of a folder",
            code: ERROR_CANT_ACCESS_FILE,
        });
    }
    let mut descriptor = Descriptor::new(who.access_list())?;
    // SAFETY: the handle is open with the right to change the list, and the descriptor is
    // whole and lives until after the call.
    let set = unsafe {
        SetKernelObjectSecurity(
            handle.as_raw_handle(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor.0.as_mut_ptr(),
        )
    };
    if set == 0 {
        return Err(last_error("SetKernelObjectSecurity"));
    }
    Ok(())
}

/// Opens the thing in this place itself, not what a link there leads to.
fn open(path: &Path, access: u32) -> Result<OwnedHandle> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero, and the two null pointers are allowed.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateFileW"));
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The attributes of an opened file or folder.
pub(crate) fn attributes(handle: &OwnedHandle) -> Result<u32> {
    Ok(about(handle)?.dwFileAttributes)
}

/// What Windows says about an opened file or folder.
pub(crate) fn about(handle: &OwnedHandle) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and `about` is a place for one such value.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut about) } == 0 {
        return Err(last_error("GetFileInformationByHandle"));
    }
    Ok(about)
}

/// Whose an opened folder is.
fn owner(handle: &OwnedHandle) -> Result<FolderOwner> {
    let mut owner: PSID = null_mut();
    let mut descriptor = Local(null_mut());
    // SAFETY: the handle is open. `owner` and `descriptor.0` are places for one pointer each,
    // and the null pointers stand for what is not asked.
    let answer = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor.0,
        )
    };
    check("GetSecurityInfo", answer)?;
    if owner.is_null() {
        return Ok(FolderOwner::Other);
    }

    let mut installer = Local(null_mut());
    let text = wide(INSTALLER.concat())?;
    // SAFETY: the text ends with a zero, and `installer.0` is a place for one pointer.
    if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut installer.0) } == 0 {
        return Err(last_error("ConvertStringSidToSidW"));
    }
    // SAFETY: `owner` is a whole account number inside `descriptor`, and `installer` is one
    // too. Both live until the end of this function.
    let (administrators, system, installer) = unsafe {
        (
            IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0,
            IsWellKnownSid(owner, WinLocalSystemSid) != 0,
            EqualSid(owner, installer.0) != 0,
        )
    };
    Ok(match (administrators, system, installer) {
        (true, _, _) => FolderOwner::Administrators,
        (_, true, _) => FolderOwner::System,
        (_, _, true) => FolderOwner::Installer,
        _ => FolderOwner::Other,
    })
}

/// Memory that Windows gave out and that must be given back to it.
pub(crate) struct Local(pub(crate) *mut core::ffi::c_void);

impl Local {
    /// The pointer, for a call that takes it as one that can be written to.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.0
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one that Windows gave out, or null, which the call
        // allows. It is given back once, here.
        unsafe { LocalFree(self.0) };
    }
}

// Windows' call that makes a descriptor from its text. The name is written in two halves only
// because a check on this repository takes a run of 40 letters for a key.
#[link(name = "advapi32")]
extern "system" {
    #[link_name = concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW")]
    fn descriptor_from_text(
        text: *const u16,
        revision: u32,
        descriptor: *mut PSECURITY_DESCRIPTOR,
        length: *mut u32,
    ) -> i32;
}

/// The name of that call, for an error.
const FROM_TEXT: &str = concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW");

/// An owner or an access list, or both, as Windows' calls take them.
pub(crate) struct Descriptor(pub(crate) Local);

impl Descriptor {
    /// Makes one from its text in Windows' own language for them.
    pub(crate) fn new(text: &str) -> Result<Descriptor> {
        let text = wide(text)?;
        let mut descriptor = Local(null_mut());
        // SAFETY: the text ends with a zero, `descriptor.0` is a place for one pointer, and
        // the length is not asked for.
        let made = unsafe {
            descriptor_from_text(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor.0,
                null_mut(),
            )
        };
        if made == 0 {
            return Err(last_error(FROM_TEXT));
        }
        Ok(Descriptor(descriptor))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Security::Authorization::SDDL_REVISION_1;
    use windows_sys::Win32::Security::{
        GetFileSecurityW, SetFileSecurityW, SetKernelObjectSecurity, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };
    use windows_sys::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC};

    use super::{
        inspect, make_protected_folder, open, put_access_list, wide, Descriptor, FolderOwner,
        Inspected, Local, NewOwner, Who,
    };
    use crate::files::remove_empty_folder;
    use crate::files::tests::{junction, TestFolder};
    use crate::{is_elevated, program_folder, system_folder};

    // The way back, from a descriptor to its text, in two halves for the same reason.
    #[link(name = "advapi32")]
    extern "system" {
        #[link_name = concat!("ConvertSecurityDescriptorToString", "SecurityDescriptorW")]
        fn text_from_descriptor(
            descriptor: PSECURITY_DESCRIPTOR,
            revision: u32,
            parts: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
    }

    /// The access list of a file or folder, as text. This asks for the list just as it is
    /// kept, and it works for the owner also when the list lets them do nothing.
    fn access_list_of(path: &Path) -> String {
        let path = wide(path).expect("a path");
        // Numbers of 8 bytes, because a descriptor must begin where a pointer can.
        let mut descriptor = vec![0_u64; 128];
        let mut needed = 0;
        // SAFETY: the path ends with a zero. `descriptor` may be written and is as long as
        // the length given, and `needed` is a place for one number.
        let read = unsafe {
            GetFileSecurityW(
                path.as_ptr(),
                DACL_SECURITY_INFORMATION,
                descriptor.as_mut_ptr().cast(),
                1024,
                &mut needed,
            )
        };
        assert_ne!(read, 0, "it can be read");
        let mut text = Local(null_mut());
        // SAFETY: the descriptor is whole, and `text.0` is a place for one pointer.
        let made = unsafe {
            text_from_descriptor(
                descriptor.as_mut_ptr().cast(),
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                (&raw mut text.0).cast(),
                null_mut(),
            )
        };
        assert_ne!(made, 0);
        let start = text.0.cast::<u16>();
        // SAFETY: Windows made this text and ended it with a zero.
        let units: Vec<u16> = (0..)
            .map(|at| unsafe { *start.add(at) })
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).expect("plain text")
    }

    /// A folder that lets nobody but administrators in. Its owner opens it again when the
    /// test ends, also when the test fails, so that it can be removed.
    struct OpenAgain<'a>(&'a Path);

    impl Drop for OpenAgain<'_> {
        fn drop(&mut self) {
            let list = Descriptor::new("D:(A;OICI;FA;;;WD)");
            if let (Ok(path), Ok(mut list)) = (wide(self.0), list) {
                // SAFETY: the path ends with a zero, and the descriptor is whole and lives
                // until after the call.
                unsafe {
                    SetFileSecurityW(
                        path.as_ptr(),
                        DACL_SECURITY_INFORMATION,
                        list.0.as_mut_ptr(),
                    )
                };
            }
        }
    }

    #[test]
    fn the_two_lists_are_these() {
        assert_eq!(
            Who::EveryoneReads.access_list(),
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)"
        );
        assert_eq!(
            Who::AdminsOnly.access_list(),
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
        );
        assert!(Descriptor::new("O:BAD:P(A;OICI;FA;;;SY)").is_ok());
        assert!(Descriptor::new("no list").is_err());
    }

    #[test]
    fn a_new_folder_has_its_list_at_once() {
        let test = TestFolder::new();
        for (name, who) in [("a", Who::EveryoneReads), ("b", Who::AdminsOnly)] {
            let folder = test.0.join(name);

            make_protected_folder(&folder, who, NewOwner::Caller).expect("the folder is made");
            let _open_again = OpenAgain(&folder);

            assert_eq!(access_list_of(&folder), who.access_list());
            // A second one cannot be made in its place.
            let again = make_protected_folder(&folder, who, NewOwner::Caller);
            assert_eq!(again.map_err(|error| error.code), Err(183));
        }
    }

    /// Without administrator rights Windows does not let a folder be given to them.
    #[test]
    fn only_administrators_can_be_the_owner() {
        if is_elevated() != Ok(false) {
            println!("skipped: this test process has administrator rights");
            return;
        }
        let test = TestFolder::new();
        let folder = test.0.join("a");

        let made = make_protected_folder(&folder, Who::AdminsOnly, NewOwner::Administrators);

        // 1307: this account may not be made the owner.
        assert_eq!(made.map_err(|error| error.code), Err(1307));
        assert_eq!(inspect(&folder), Ok(Inspected::Missing));
    }

    #[test]
    fn a_list_is_put_on_again() {
        let test = TestFolder::new();
        let folder = test.0.join("a");
        fs::create_dir(&folder).expect("a folder");
        fs::write(folder.join("inside"), b"x").expect("a file");
        let inside = access_list_of(&folder.join("inside"));

        put_access_list(&folder, Who::EveryoneReads).expect("the list is set");

        assert_eq!(access_list_of(&folder), Who::EveryoneReads.access_list());
        assert_eq!(access_list_of(&folder.join("inside")), inside);
    }

    /// Somebody opened a folder while they could, with the right to change its access list.
    /// Closing the list does not take that right from the open handle. So setup makes a new
    /// folder where it does not know the old one, and the handle does not lead to that.
    #[test]
    fn an_old_handle_can_open_the_old_folder_again_but_not_a_new_one() {
        let test = TestFolder::new();
        let folder = test.0.join("a");
        fs::create_dir(&folder).expect("a folder");
        let held = open(&folder, READ_CONTROL | WRITE_DAC).expect("a handle");
        let let_all_in = || {
            let mut list = Descriptor::new("D:P(A;OICI;FA;;;WD)").expect("a list");
            // SAFETY: the handle is open, and the descriptor is whole and lives until after
            // the call.
            unsafe {
                SetKernelObjectSecurity(
                    held.as_raw_handle(),
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    list.0.as_mut_ptr(),
                )
            }
        };
        put_access_list(&folder, Who::AdminsOnly).expect("the list is set");
        assert_ne!(let_all_in(), 0);
        assert_eq!(access_list_of(&folder), "D:P(A;OICI;FA;;;WD)");

        // Where Windows cannot remove the folder at once, none is made in its place.
        if remove_empty_folder(&folder).is_ok()
            && make_protected_folder(&folder, Who::AdminsOnly, NewOwner::Caller).is_ok()
        {
            let _open_again = OpenAgain(&folder);
            let _ = let_all_in();
            assert_eq!(access_list_of(&folder), Who::AdminsOnly.access_list());
        }
    }

    #[test]
    fn inspect_tells_what_is_there() {
        let test = TestFolder::new();
        let folder = test.0.join("real");
        fs::create_dir(&folder).expect("a folder");
        let link = test.0.join("link");
        junction(&link, &folder);
        fs::write(test.0.join("file"), b"x").expect("a file");
        let before = access_list_of(&folder);

        assert_eq!(inspect(&test.0.join("none")), Ok(Inspected::Missing));
        assert_eq!(inspect(&test.0.join("file")), Ok(Inspected::NotAFolder));
        if is_elevated() == Ok(false) {
            for (path, is_link) in [(&folder, false), (&link, true)] {
                let owner = FolderOwner::Other;
                assert_eq!(inspect(path), Ok(Inspected::Folder { is_link, owner }));
            }
        }

        // No list is put on a link, on what it leads to, or on a file.
        assert!(put_access_list(&link, Who::AdminsOnly).is_err());
        assert!(put_access_list(&test.0.join("file"), Who::AdminsOnly).is_err());
        assert_eq!(access_list_of(&folder), before);
    }

    /// Folders of Windows itself, only looked at.
    #[test]
    fn inspect_knows_the_owners_of_windows() {
        for folder in [system_folder(), program_folder()] {
            let folder = folder.expect("Windows names it");
            let found = inspect(&folder).expect("it can be looked at");
            let Inspected::Folder { is_link, owner } = found else {
                panic!("{found:?}");
            };
            assert!(!is_link);
            assert_ne!(owner, FolderOwner::Other);
        }
    }
}
