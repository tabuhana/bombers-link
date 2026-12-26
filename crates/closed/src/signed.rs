// Who signed a program, as Windows sees it. The file is only read.

use std::io::Result;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null;

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};

// Nothing when nobody did, when it was changed after that, or when it is somebody Windows doesn't trust.
pub fn signer(program: &Path) -> Result<Option<String>> {
    let path = super::wide(std::path::absolute(program)?);
    // SAFETY: all zeroes is how these are meant to start, everything pointed at lives until the end, and what Windows
    // holds for this is let go of last.
    unsafe {
        let mut file: WINTRUST_FILE_INFO = zeroed();
        (file.cbStruct, file.pcwszFilePath) = (size_of::<WINTRUST_FILE_INFO>() as u32, path.as_ptr());
        let mut asked: WINTRUST_DATA = zeroed();
        asked.cbStruct = size_of::<WINTRUST_DATA>() as u32;
        (asked.dwUIChoice, asked.fdwRevocationChecks, asked.dwUnionChoice) = (WTD_UI_NONE, WTD_REVOKE_NONE, WTD_CHOICE_FILE);
        (asked.Anonymous, asked.dwStateAction) = (WINTRUST_DATA_0 { pFile: &mut file }, WTD_STATEACTION_VERIFY);
        asked.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
        let mut how = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let fine = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut how, (&raw mut asked).cast()) == 0;
        let name = if fine { name(&asked) } else { None };
        asked.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut how, (&raw mut asked).cast());
        Ok(name)
    }
}

// Only for one that Windows just found fine, and that it still holds.
unsafe fn name(asked: &WINTRUST_DATA) -> Option<String> {
    let mut letters = [0u16; 256];
    // SAFETY: each answer is looked at before it is used, and there is room for as many letters as is said.
    let long = unsafe {
        let found = WTHelperProvDataFromStateData(asked.hWVTStateData);
        let signer = if found.is_null() { return None } else { WTHelperGetProvSignerFromChain(found, 0, 0, 0) };
        let paper = if signer.is_null() { return None } else { WTHelperGetProvCertFromChain(signer, 0) };
        if paper.is_null() {
            return None;
        }
        CertGetNameStringW((*paper).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, null(), letters.as_mut_ptr(), 256)
    };
    // The zero at its end counts too.
    let name = String::from_utf16_lossy(&letters[..(long as usize).saturating_sub(1)]);
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_changed_and_unsigned() {
        let real = Path::new(&std::env::var_os("ProgramFiles").unwrap()).join("Windows Defender").join("MpCmdRun.exe");
        assert!(signer(&real).unwrap().unwrap().contains("Microsoft"));
        let folder = tempfile::tempdir().unwrap();
        let changed = folder.path().join("changed.exe");
        let mut bytes = std::fs::read(&real).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&changed, bytes).unwrap();
        assert_eq!(signer(&changed).unwrap(), None);
        assert_eq!(signer(&std::env::current_exe().unwrap()).unwrap(), None);
    }
}
