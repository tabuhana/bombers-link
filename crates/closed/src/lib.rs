// A closed box for code nobody here wrote: Windows' own app container, with nothing allowed.
// What runs in it, and everything that starts, reaches the folders it was given and Windows' own files, and no network.

mod signed;

use std::ffi::{OsStr, OsString, c_void};
use std::fs::{self, File};
use std::io::{Error, Result};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SET_ACCESS,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, CreateRestrictedToken, CreateWellKnownSid, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE,
    EqualSid, FreeSid, GetAce, GetSidSubAuthority, GetTokenInformation, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_CAPABILITIES, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, SetTokenInformation,
    TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DEFAULT_DACL, TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_QUERY, TokenDefaultDacl,
    TokenLogonSid, TokenSessionId, WELL_KNOWN_SID_TYPE, WinBuiltinUsersSid, WinWorldSid,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

pub use signed::signer;

const MOST_PROGRAMS: u32 = 64;
const READ: u32 = 0x0012_00a9;
// Everything but changing who may do what.
const CHANGE: u32 = 0x0013_01bf;

pub struct Closed<'a> {
    // Each app has a box of its own, which can't reach another's.
    pub name: &'a str,
    pub program: &'a Path,
    pub args: &'a [OsString],
    // The one folder it can change, and where in it it starts.
    pub folder: &'a Path,
    pub starts_in: &'a Path,
    // Another it can change, for what is only there while it runs.
    pub own: &'a Path,
    pub reads: &'a [&'a Path],
    // All it is told about this PC.
    pub env: &'a [(OsString, OsString)],
    // Where what it says goes. Outside its folder, so it can't be swapped for something else.
    pub says: File,
}

#[derive(Debug, PartialEq)]
pub enum Ended {
    With(u32),
    TookTooLong,
}

impl Closed<'_> {
    // Comes back when the program has ended. Whatever it started ends with it.
    pub fn run(self, longest: Duration) -> Result<Ended> {
        self.start()?.wait(longest)
    }

    pub fn start(self) -> Result<Running> {
        let who = Who::of(self.name)?;
        who.may(self.folder, CHANGE)?;
        // Where Windows tells the program to put what is only there for a while. It doesn't make it by itself.
        fs::create_dir_all(self.own.join("Packages").join(self.name).join("AC").join("Temp"))?;
        who.may(self.own, CHANGE)?;
        self.reads.iter().try_for_each(|folder| who.may(folder, READ))?;
        let job = job()?;
        let nothing = File::open("NUL")?;
        let handles = [nothing.as_raw_handle(), self.says.as_raw_handle()];
        for handle in handles {
            // SAFETY: both files are open until this is over.
            yes(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
        }
        let may = SECURITY_CAPABILITIES { AppContainerSid: who.id, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0 };
        let jobs = [job.as_raw_handle()];
        let mut with = Attributes::new(3)?;
        with.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &may)?;
        with.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        with.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;

        // SAFETY: all zeroes is how both are meant to start.
        let (mut start, mut started): (STARTUPINFOEXW, PROCESS_INFORMATION) = unsafe { (zeroed(), zeroed()) };
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = handles[0];
        start.StartupInfo.hStdOutput = handles[1];
        start.StartupInfo.hStdError = handles[1];
        start.lpAttributeList = with.0.as_mut_ptr().cast();
        let rights = rights(&who)?;
        let mut line = line(self.program, self.args);
        // Windows won't open a box without this one, and puts a place of the box's own in it.
        let mut env = self.env.to_vec();
        env.push(("LOCALAPPDATA".into(), self.own.into()));
        let env = block(&env);
        // SAFETY: everything pointed at lives until after the call, and the texts end in a zero.
        yes(unsafe {
            CreateProcessAsUserW(
                rights.as_raw_handle(),
                wide(self.program).as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                env.as_ptr().cast(),
                wide(self.starts_in).as_ptr(),
                &start.StartupInfo,
                &mut started,
            )
        })?;
        // SAFETY: Windows just gave these two to us.
        let (program, _thread) =
            unsafe { (OwnedHandle::from_raw_handle(started.hProcess), OwnedHandle::from_raw_handle(started.hThread)) };
        Ok(Running { program, job, who })
    }
}

// Everything in the box ends when this is let go. Windows forgets who the box was last.
pub struct Running {
    program: OwnedHandle,
    job: OwnedHandle,
    who: Who,
}

impl Running {
    pub fn wait(self, longest: Duration) -> Result<Ended> {
        match self.ended(longest)? {
            Some(code) => Ok(Ended::With(code)),
            None => {
                // SAFETY: the job's handle is ours and open.
                yes(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })?;
                Ok(Ended::TookTooLong)
            }
        }
    }

    // What it ended with, if it does before this long.
    pub fn ended(&self, longest: Duration) -> Result<Option<u32>> {
        let longest = u32::try_from(longest.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the program's handle is ours and open.
        match unsafe { WaitForSingleObject(self.program.as_raw_handle(), longest) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: as above.
                yes(unsafe { GetExitCodeProcess(self.program.as_raw_handle(), &mut code) })?;
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(Error::last_os_error()),
        }
    }

    // How many programs are in the box now. The first may have ended and left another one going.
    pub fn still_running(&self) -> Result<u32> {
        // SAFETY: the job's handle is ours and open, and there is room for the answer.
        unsafe {
            let mut said: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            let size = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
            let job = self.job.as_raw_handle();
            yes(QueryInformationJobObject(job, JobObjectBasicAccountingInformation, (&raw mut said).cast(), size, null_mut()))?;
            Ok(said.ActiveProcesses)
        }
    }

    // Where a channel that the box made under `LOCAL\` is for the rest of this PC. It is open to the person whose PC it
    // is and to the box itself: no other box, no other person, and nothing over the network.
    pub fn channel(&self, name: &str) -> Result<PathBuf> {
        let (mut id, mut session, mut size) = (null_mut(), 0u32, 0);
        // SAFETY: each place is ours and as big as is said, and the text ends in a zero and is freed.
        unsafe {
            let own = own_rights(TOKEN_QUERY)?;
            yes(GetTokenInformation(own.as_raw_handle(), TokenSessionId, (&raw mut session).cast(), 4, &mut size))?;
            yes(ConvertSidToStringSidW(self.who.id, &mut id))?;
            let long = (0..).take_while(|at| *id.add(*at) != 0).count();
            let who = String::from_utf16_lossy(std::slice::from_raw_parts(id, long));
            LocalFree(id.cast());
            Ok(format!(r"\\.\pipe\Sessions\{session}\AppContainerNamedObjects\{who}\{name}").into())
        }
    }
}

// Who the box is to Windows. It is on Windows' list of boxes, with an empty folder there, only while it is open.
struct Who {
    id: PSID,
    // Its second name, for the lock on the person's rights. Nobody on the PC has it.
    second: [u32; 7],
    name: Vec<u16>,
}

impl Who {
    fn of(name: &str) -> Result<Self> {
        let (mut id, name) = (null_mut(), wide(name));
        // SAFETY: the name ends in a zero, and `id` is only used when Windows says it was filled in.
        let said = unsafe {
            match CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), null(), 0, &mut id) {
                // Left over from a time Link was stopped halfway.
                there if there == there_already() => DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut id),
                said => said,
            }
        };
        if said < 0 { Err(Error::from_raw_os_error(said)) } else { Ok(Self { id, second: second(id), name }) }
    }

    fn second(&self) -> PSID {
        self.second.as_ptr().cast_mut().cast()
    }

    // Both locks have to open, so both names are let in.
    fn entries(&self, what: u32, reaching: u32) -> [EXPLICIT_ACCESS_W; 2] {
        [self.id, self.second()].map(|id| EXPLICIT_ACCESS_W {
            grfAccessPermissions: what,
            grfAccessMode: SET_ACCESS,
            grfInheritance: reaching,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: id.cast(),
            },
        })
    }

    // Adds the box to those who may use a folder and all that is in it.
    fn may(&self, folder: &Path, what: u32) -> Result<()> {
        let path = wide(folder);
        let (mut old, mut all, mut new): (*mut ACL, PSECURITY_DESCRIPTOR, *mut ACL) = (null_mut(), null_mut(), null_mut());
        let entries = self.entries(what, SUB_CONTAINERS_AND_OBJECTS_INHERIT);
        // SAFETY: `old` points into `all`, which is freed last. `new` is Windows' own copy.
        unsafe {
            let got = GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut old,
                null_mut(),
                &mut all,
            );
            // Telling every file in it again would take seconds each time an app opens.
            if got == 0 && self.has(old, what) {
                LocalFree(all);
                return Ok(());
            }
            let done = zero(got).and_then(|()| zero(SetEntriesInAclW(2, entries.as_ptr(), old, &mut new))).and_then(|()| {
                zero(SetNamedSecurityInfoW(
                    path.as_ptr().cast_mut(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    new,
                    null_mut(),
                ))
            });
            LocalFree(new.cast());
            LocalFree(all);
            done
        }
    }

    // Whether both names are on a folder's list already, for this much and for all that is in it.
    unsafe fn has(&self, list: *const ACL, what: u32) -> bool {
        const ALLOWED: u8 = 0;
        let is_there = |id: PSID| {
            // SAFETY: the list is whole, and one that allows something has the name right behind it.
            !list.is_null()
                && (0..u32::from(unsafe { (*list).AceCount })).any(|at| unsafe {
                    let mut one = null_mut();
                    if GetAce(list, at, &mut one) == 0 {
                        return false;
                    }
                    let one = one.cast::<ACCESS_ALLOWED_ACE>();
                    (*one).Header.AceType == ALLOWED
                        && u32::from((*one).Header.AceFlags) == SUB_CONTAINERS_AND_OBJECTS_INHERIT
                        && (*one).Mask == what
                        && EqualSid((&raw mut (*one).SidStart).cast(), id) != 0
                })
        };
        is_there(self.id) && is_there(self.second())
    }
}

impl Drop for Who {
    fn drop(&mut self) {
        // SAFETY: both came from `of`, and nothing uses them after this.
        unsafe {
            DeleteAppContainerProfile(self.name.as_ptr());
            FreeSid(self.id);
        }
    }
}

// Made from the first name, in the shape Windows gives to a person on some PC.
fn second(id: PSID) -> [u32; 7] {
    // SAFETY: the name of a box always has more than five parts.
    let part = |at| unsafe { *GetSidSubAuthority(id, at) };
    [u32::from_le_bytes([1, 5, 0, 0]), u32::from_le_bytes([0, 0, 0, 5]), 21, part(1), part(2), part(3), part(4)]
}

// The rights of the person using this PC, cut down to what everybody has. The app container alone still lets the
// person's own Windows settings be read, and some people keep keys in those.
fn rights(who: &Who) -> Result<OwnedHandle> {
    let known = |which: WELL_KNOWN_SID_TYPE| -> Result<Vec<u32>> {
        let mut size = SECURITY_MAX_SID_SIZE;
        let mut id = vec![0u32; size.div_ceil(4) as usize];
        // SAFETY: there is room for the longest there can be.
        yes(unsafe { CreateWellKnownSid(which, null_mut(), id.as_mut_ptr().cast(), &mut size) })?;
        Ok(id)
    };
    let (mut everybody, mut users) = (known(WinWorldSid)?, known(WinBuiltinUsersSid)?);
    // SAFETY: each place is ours and as big as is said, and what Windows hands out is closed or freed.
    unsafe {
        let own = own_rights(TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT)?;
        // Who is signed in right now. A program can't start on this screen without it.
        let mut signed_in = vec![0usize; 64];
        let mut size = 0;
        yes(GetTokenInformation(own.as_raw_handle(), TokenLogonSid, signed_in.as_mut_ptr().cast(), 512, &mut size))?;
        let signed_in = (*signed_in.as_ptr().cast::<TOKEN_GROUPS>()).Groups[0].Sid;
        let only = [everybody.as_mut_ptr().cast(), users.as_mut_ptr().cast(), signed_in, who.second()];
        let only = only.map(|id| SID_AND_ATTRIBUTES { Sid: id, Attributes: 0 });
        let mut less = null_mut();
        yes(CreateRestrictedToken(
            own.as_raw_handle(),
            DISABLE_MAX_PRIVILEGE,
            0,
            null(),
            0,
            null(),
            4,
            only.as_ptr(),
            &mut less,
        ))?;
        let less = OwnedHandle::from_raw_handle(less);
        // What it makes itself has to stay open to it.
        let mut usual = vec![0usize; 512];
        yes(GetTokenInformation(less.as_raw_handle(), TokenDefaultDacl, usual.as_mut_ptr().cast(), 4096, &mut size))?;
        let usual = (*usual.as_ptr().cast::<TOKEN_DEFAULT_DACL>()).DefaultDacl;
        let mut new = null_mut();
        zero(SetEntriesInAclW(2, who.entries(GENERIC_ALL, NO_INHERITANCE).as_ptr(), usual, &mut new))?;
        let with = TOKEN_DEFAULT_DACL { DefaultDacl: new };
        let size = size_of::<TOKEN_DEFAULT_DACL>() as u32;
        let done = yes(SetTokenInformation(less.as_raw_handle(), TokenDefaultDacl, (&raw const with).cast(), size));
        LocalFree(new.cast());
        done.map(|()| less)
    }
}

// Those of the person using this PC.
fn own_rights(to: u32) -> Result<OwnedHandle> {
    let mut own = null_mut();
    // SAFETY: Windows fills it in, and then it is ours.
    unsafe {
        yes(OpenProcessToken(GetCurrentProcess(), to, &mut own))?;
        Ok(OwnedHandle::from_raw_handle(own))
    }
}

// Everything in the box ends when this is closed, also when Link itself is stopped.
fn job() -> Result<OwnedHandle> {
    // SAFETY: the structs are the ones these calls ask for, with their own sizes.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = MOST_PROGRAMS;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        yes(SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size))?;
        // No clipboard, no other program's windows, no changing or closing Windows.
        let screen = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: 0xff };
        let size = size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32;
        yes(SetInformationJobObject(job.as_raw_handle(), JobObjectBasicUIRestrictions, (&raw const screen).cast(), size))?;
        Ok(job)
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> Result<Self> {
        let mut size = 0;
        // SAFETY: the first call only says how much room is needed, and the second gets that much.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
            yes(InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), count, 0, &mut size))?;
            Ok(Self(room))
        }
    }

    // Windows keeps pointing at `value`, so it has to be there until the program has started.
    fn set<T>(&mut self, which: u32, value: &T) -> Result<()> {
        let value: *const c_void = (&raw const *value).cast();
        // SAFETY: `run` keeps every value until after the program has started.
        yes(unsafe {
            UpdateProcThreadAttribute(self.0.as_mut_ptr().cast(), 0, which as usize, value, size_of::<T>(), null_mut(), null())
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: it was set up in `new`.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

// What Windows says when a box is on its list, in the shape these calls say it.
const fn there_already() -> i32 {
    (0x8007_0000 | ERROR_ALREADY_EXISTS) as i32
}

fn yes(said: i32) -> Result<()> {
    if said == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

fn zero(said: u32) -> Result<()> {
    if said == 0 { Ok(()) } else { Err(Error::from_raw_os_error(said as i32)) }
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn block(env: &[(OsString, OsString)]) -> Vec<u16> {
    let mut all: Vec<u16> = Vec::new();
    for (name, value) in env {
        all.extend(name.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
    }
    // An empty one still ends in two.
    all.extend(if env.is_empty() { vec![0, 0] } else { vec![0] });
    all
}

// One line, in the way every Windows program takes it apart again.
fn line(program: &Path, args: &[OsString]) -> Vec<u16> {
    let (quote, slash) = (u16::from(b'"'), u16::from(b'\\'));
    let mut line = Vec::new();
    for arg in [program.as_os_str()].into_iter().chain(args.iter().map(OsString::as_os_str)) {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        line.push(quote);
        let mut slashes = 0;
        for unit in arg.encode_wide() {
            if unit == quote {
                // Those before a quote count double, and one more is for the quote itself.
                line.extend(std::iter::repeat_n(slash, slashes + 1));
            }
            slashes = if unit == slash { slashes + 1 } else { 0 };
            line.push(unit);
        }
        line.extend(std::iter::repeat_n(slash, slashes));
        line.push(quote);
    }
    line.push(0);
    line
}

const _: () = assert!(size_of::<HANDLE>() == size_of::<usize>());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_comes_apart_the_same() {
        let args = ["a b", "", r#"say "hi""#, r"ends in \", r#"\\"x"#].map(OsString::from);
        let line = String::from_utf16(&line(Path::new(r"C:\x y\z.exe"), &args)).unwrap();
        assert_eq!(line, "\"C:\\x y\\z.exe\" \"a b\" \"\" \"say \\\"hi\\\"\" \"ends in \\\\\" \"\\\\\\\\\\\"x\"\0");
    }
}
