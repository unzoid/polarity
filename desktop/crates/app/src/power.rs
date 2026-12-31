//! Whether the user asked the device to save power.

#[cfg(windows)]
pub fn is_saving() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the call only writes to `status`, which outlives it.
    unsafe { GetSystemPowerStatus(&raw mut status) }.is_ok() && status.SystemStatusFlag == 1
}

#[cfg(target_os = "macos")]
pub fn is_saving() -> bool {
    objc2::available!(macos = 12.0) && objc2_foundation::NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_saving() -> bool {
    false
}
