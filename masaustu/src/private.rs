//! Kayıt klasörünü bu Windows kullanıcısına kapatır. `%LOCALAPPDATA%`'nın izinleri başka hesaplara
//! da okuma ve yazma verebiliyor, o miras burada kesilir.

use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::net::wide;

/// Klasör ve içindekiler yalnızca bu kullanıcıya ve SYSTEM'e açık kalır.
pub fn lock(folder: &Path) -> io::Result<()> {
    let sddl = wide(&format!("D:P(A;OICI;FA;;;{})(A;OICI;FA;;;SY)", user()?));
    let path = wide(&folder.to_string_lossy());
    unsafe {
        let mut descriptor = null_mut();
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()))?;
        let (mut present, mut defaulted, mut acl) = (0, 0, null_mut());
        let read = check(GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted));
        let flags = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        let status = match read {
            Ok(()) => SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, flags, null_mut(), null_mut(), acl, null()),
            Err(_) => 0,
        };
        LocalFree(descriptor);
        read?;
        match status {
            0 => Ok(()),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn user() -> io::Result<String> {
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token))?;
        // u64: TOKEN_USER içindeki işaretçi hizalı olmalı.
        let mut buffer = [0u64; 32];
        let mut length = 0;
        let read = check(GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, &mut length));
        CloseHandle(token);
        read?;
        let mut text = null_mut();
        check(ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text))?;
        let end = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, end));
        LocalFree(text.cast());
        Ok(sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baska_hesaplarin_izni_kalmaz() {
        let folder = std::env::temp_dir().join(format!("kanca-izin-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("once.db"), "x").unwrap();
        lock(&folder).unwrap();
        std::fs::write(folder.join("sonra.db"), "x").unwrap();
        for name in ["once.db", "sonra.db"] {
            let output = std::process::Command::new("icacls").arg(folder.join(name)).output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            // Kullanıcı ve SYSTEM, başka satır yok.
            assert_eq!(text.matches(":(").count(), 2, "{text}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
