//! The native host's Windows calls: letting the app come to the front, reading and writing its
//! registry entries.
#![allow(unsafe_code)]

/// Let process `pid` (the app) bring its windows to the front. Windows refuses that to a program
/// in the background (the foreground lock), so a window opened at the browser's request (Options
/// from the video button, Download File Info) would open behind it. The browser is in front and
/// started this host, which lets the host pass that right on. Nothing happens when it can't.
pub fn allow_foreground(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: a plain call with a process id; it fails harmlessly for a wrong or ended one.
    unsafe {
        AllowSetForegroundWindow(pid);
    }
}

/// The default value of the key at `place` (HKLM or HKCU, in its view: #1688), when it is a
/// string.
pub fn reg_string(place: &mdm_ipc::browsers::RegPlace) -> Option<String> {
    use mdm_ipc::browsers::RegView;
    use std::ffi::c_void;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
        RRF_SUBKEY_WOW6464KEY, RegGetValueW,
    };
    let root = if place.machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    // The computer's 32-bit view is WOW6432Node's (32-bit Windows has one view: ignored there).
    let view = match place.view {
        Some(RegView::Machine32) => RRF_SUBKEY_WOW6432KEY,
        Some(RegView::Machine64) => RRF_SUBKEY_WOW6464KEY,
        _ => 0,
    };
    let key: Vec<u16> = place.key.encode_utf16().chain(Some(0)).collect();
    let mut buf = vec![0u16; 2048];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: a registry read into `buf`, whose size in bytes is passed in `size`; a null value
    // name reads the key's default value.
    let rc = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ | view,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// The root key and the view flag (`KEY_WOW64_32KEY`, `KEY_WOW64_64KEY`, or none) of `place`,
/// for opening, creating or deleting its key.
fn root_and_view(
    place: &mdm_ipc::browsers::RegPlace,
) -> (windows_sys::Win32::System::Registry::HKEY, u32) {
    use mdm_ipc::browsers::RegView;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    };
    let root = if place.machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let view = match place.view {
        Some(RegView::Machine32) => KEY_WOW64_32KEY,
        Some(RegView::Machine64) => KEY_WOW64_64KEY,
        _ => 0,
    };
    (root, view)
}

/// Sets the string value `name` (None: the key's default value) of the key at `place` to
/// `value`, making the key (and the keys above it) when it isn't there. Through the registry's
/// own calls, never reg.exe: Windows' "Prevent access to registry editing tools" policy turns
/// reg.exe off (an organization's PCs, a school's, some tuned copies of Windows), and security
/// software can stop it, while a program's own writes to its user's keys still work.
pub fn reg_set(
    place: &mdm_ipc::browsers::RegPlace,
    name: Option<&str>,
    value: &str,
) -> std::io::Result<()> {
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegSetValueExW,
    };
    let (root, view) = root_and_view(place);
    let key: Vec<u16> = place.key.encode_utf16().chain(Some(0)).collect();
    let name: Option<Vec<u16>> = name.map(|n| n.encode_utf16().chain(Some(0)).collect());
    // REG_SZ's data: the string with its terminating null, in bytes.
    let data: Vec<u8> = value
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let size = u32::try_from(data.len()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let mut opened: HKEY = std::ptr::null_mut();
    // SAFETY: `key` is a null-terminated UTF-16 string that outlives the call; no class, default
    // security; `opened` receives the key's handle, closed below.
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | view,
            std::ptr::null(),
            &mut opened,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    // SAFETY: `opened` is the key just opened for setting values; `name` (or null, the default
    // value) is null-terminated; `data` holds `size` bytes, a null-terminated UTF-16 string.
    let rc = unsafe {
        RegSetValueExW(
            opened,
            name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
            0,
            REG_SZ,
            data.as_ptr(),
            size,
        )
    };
    // SAFETY: closes the handle opened above, once.
    unsafe {
        RegCloseKey(opened);
    }
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

/// Removes the key at `place` (one without keys under it, as the host's entries are); a key
/// that isn't there is no error. Through the registry's own calls, as [`reg_set`].
pub fn reg_remove(place: &mdm_ipc::browsers::RegPlace) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows_sys::Win32::System::Registry::RegDeleteKeyExW;
    let (root, view) = root_and_view(place);
    let key: Vec<u16> = place.key.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `key` is a null-terminated UTF-16 string that outlives the call.
    let rc = unsafe { RegDeleteKeyExW(root, key.as_ptr(), view, 0) };
    match rc {
        0 | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        rc => Err(std::io::Error::from_raw_os_error(rc as i32)),
    }
}
