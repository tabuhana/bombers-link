// Lets Node start other programs from inside a box. It talks to them over named channels, and Windows only lets a box
// make those under `LOCAL\`, for whoever is named. Node does neither, so it waits forever for a channel it can't have.
// Each Node in a box loads this first. It changes nothing on the disk, and opens nothing that the box keeps shut.

use std::ffi::{CStr, c_void};
use std::mem::{size_of, zeroed};
use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, InitializeSecurityDescriptor, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
    TOKEN_DEFAULT_DACL, TOKEN_QUERY, TokenDefaultDacl,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileA, CreateFileW};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Pipes::{CreateNamedPipeA, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

// Node calls this when it has loaded the file, and hands on what it gets back.
#[unsafe(no_mangle)]
pub extern "C" fn napi_register_module_v1(_node: *mut c_void, exports: *mut c_void) -> *mut c_void {
    // SAFETY: Node's own program is loaded for as long as it runs, and it has only one thread this early.
    unsafe { swap() };
    exports
}

// Puts our four in the list where a program keeps the places of the Windows calls it uses.
unsafe fn swap() {
    let ours: [(&CStr, *const c_void); 4] = [
        (c"CreateNamedPipeA", make_a as *const c_void),
        (c"CreateNamedPipeW", make_w as *const c_void),
        (c"CreateFileA", open_a as *const c_void),
        (c"CreateFileW", open_w as *const c_void),
    ];
    unsafe {
        let program = GetModuleHandleW(null()).cast::<u8>();
        let number = |at: usize| program.add(at).cast::<u32>().read_unaligned() as usize;
        // Where the headers are, and in them where the list of used libraries is.
        let mut library = number(number(0x3c) + 24 + 120);
        while number(library + 12) != 0 {
            let (names, places) = (number(library), number(library + 16));
            library += 20;
            for at in (0..).step_by(size_of::<usize>()) {
                let name = program.add(names + at).cast::<usize>().read_unaligned();
                if names == 0 || name == 0 {
                    break;
                }
                // Some are known by a number and have no name.
                if name >> 63 == 1 {
                    continue;
                }
                let name = CStr::from_ptr(program.add(name + 2).cast());
                if let Some((_, own)) = ours.iter().find(|(wanted, _)| *wanted == name) {
                    let place = program.add(places + at).cast::<*const c_void>();
                    let mut before = 0;
                    if VirtualProtect(place.cast(), size_of::<usize>(), PAGE_READWRITE, &mut before) != 0 {
                        place.write(*own);
                        VirtualProtect(place.cast(), size_of::<usize>(), before, &mut before);
                    }
                }
            }
        }
    }
}

// `\\?\pipe\uv\1` becomes `\\.\pipe\LOCAL\uv\1`. Anything that isn't a channel stays what it was.
fn local<T: Copy + PartialEq + From<u8>>(name: &[T]) -> Option<Vec<T>> {
    let text = |text: &str| text.bytes().map(T::from).collect::<Vec<_>>();
    let rest = [r"\\?\pipe\", r"\\.\pipe\"].iter().find_map(|start| name.strip_prefix(&text(start)[..]))?;
    (!rest.starts_with(&text(r"LOCAL\"))).then(|| [text(r"\\.\pipe\LOCAL\"), rest.to_vec(), text("\0")].concat())
}

unsafe fn local_name<T: Copy + PartialEq + From<u8>>(name: *const T) -> Option<Vec<T>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: a name given to Windows ends in a zero.
    unsafe {
        let long = (0..).take_while(|at| *name.add(*at) != T::from(0)).count();
        local(std::slice::from_raw_parts(name, long))
    }
}

// Calls `make` with a channel open to whoever anything else from this box is open to, unless it was said who.
unsafe fn for_the_box(asked: *const SECURITY_ATTRIBUTES, make: impl FnOnce(*const SECURITY_ATTRIBUTES) -> HANDLE) -> HANDLE {
    unsafe {
        if !asked.is_null() && !(*asked).lpSecurityDescriptor.is_null() {
            return make(asked);
        }
        let mut own = zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut own) == 0 {
            return make(asked);
        }
        let mut usual = [0usize; 512];
        let mut size = 0;
        let got = GetTokenInformation(own, TokenDefaultDacl, usual.as_mut_ptr().cast(), size_of_val(&usual) as u32, &mut size);
        CloseHandle(own);
        let mut who: SECURITY_DESCRIPTOR = zeroed();
        let who_at = (&raw mut who).cast();
        let usual = (*usual.as_ptr().cast::<TOKEN_DEFAULT_DACL>()).DefaultDacl;
        if got == 0 || InitializeSecurityDescriptor(who_at, 1) == 0 || SetSecurityDescriptorDacl(who_at, 1, usual, 0) == 0 {
            return make(asked);
        }
        let inherit = if asked.is_null() { 0 } else { (*asked).bInheritHandle };
        make(&SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: who_at,
            bInheritHandle: inherit,
        })
    }
}

macro_rules! made {
    ($own:ident, $windows:ident, $letter:ty) => {
        unsafe extern "system" fn $own(
            name: *const $letter,
            open: u32,
            mode: u32,
            most: u32,
            out: u32,
            into: u32,
            wait: u32,
            who: *const SECURITY_ATTRIBUTES,
        ) -> HANDLE {
            // Windows would let another PC in the house ask for a channel too.
            let mode = mode | PIPE_REJECT_REMOTE_CLIENTS;
            // SAFETY: what Node gave goes on to Windows, with only the name, the owner and that changed.
            unsafe {
                let local = local_name(name);
                let name = local.as_ref().map_or(name, |name| name.as_ptr());
                for_the_box(who, |who| $windows(name, open, mode, most, out, into, wait, who))
            }
        }
    };
}

macro_rules! opened {
    ($own:ident, $windows:ident, $letter:ty) => {
        unsafe extern "system" fn $own(
            name: *const $letter,
            access: u32,
            share: u32,
            who: *const SECURITY_ATTRIBUTES,
            how: u32,
            flags: u32,
            like: HANDLE,
        ) -> HANDLE {
            // SAFETY: what Node gave goes on to Windows, with only the name of a channel changed.
            unsafe {
                let local = local_name(name);
                let name = local.as_ref().map_or(name, |name| name.as_ptr());
                $windows(name, access, share, who, how, flags, like)
            }
        }
    };
}

made!(make_a, CreateNamedPipeA, u8);
made!(make_w, CreateNamedPipeW, u16);
opened!(open_a, CreateFileA, u8);
opened!(open_w, CreateFileW, u16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_channels_get_another_name() {
        assert_eq!(local(br"\\?\pipe\uv\1").unwrap(), b"\\\\.\\pipe\\LOCAL\\uv\\1\0");
        assert_eq!(local(br"\\.\pipe\x").unwrap(), b"\\\\.\\pipe\\LOCAL\\x\0");
        for other in [&br"\\.\pipe\LOCAL\x"[..], br"C:\pipe\x", br"\\server\pipe\x", br"\\?\C:\x", b""] {
            assert_eq!(local(other), None);
        }
    }
}
