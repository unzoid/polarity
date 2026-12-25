//! What Windows is told about this app, only for whoever is signed in there.

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, Result};

/// The text at `name`, or the one of the key itself.
pub fn read(key: &str, name: Option<&str>) -> Option<String> {
    let (key, name) = (HSTRING::from(key), name.map(HSTRING::from));
    let name = name.as_ref().map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut bytes = 0;
    // SAFETY: Windows only writes how long the text is, and then no more than that many bytes.
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, name, kinds, None, None, Some(&raw mut bytes)).ok().ok()?;
        let mut text = vec![0_u16; (bytes as usize).div_ceil(2)];
        let to = Some(text.as_mut_ptr().cast());
        RegGetValueW(HKEY_CURRENT_USER, &key, name, kinds, None, to, Some(&raw mut bytes)).ok().ok()?;
        let end = text.iter().position(|letter| *letter == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }
}

pub fn write(key: &str, name: Option<&str>, value: &str) -> Result<()> {
    let (key, name, value) = (HSTRING::from(key), name.map(HSTRING::from), HSTRING::from(value));
    let name = name.as_ref().map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let bytes = (value.len() as u32 + 1) * 2;
    // SAFETY: The text ends with a zero, which is counted.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, name, REG_SZ.0, Some(value.as_ptr().cast()), bytes) }.ok()
}

/// Takes away one text, if it is there.
pub fn forget(key: &str, name: &str) -> Result<()> {
    // SAFETY: Both are texts that end with a zero.
    let gone = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if gone == ERROR_FILE_NOT_FOUND { Ok(()) } else { gone.ok() }
}

/// Takes away a key with all that is below it, if it is there.
pub fn remove(key: &str) -> Result<()> {
    // SAFETY: It is a text that ends with a zero.
    let gone = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    if gone == ERROR_FILE_NOT_FOUND { Ok(()) } else { gone.ok() }
}
