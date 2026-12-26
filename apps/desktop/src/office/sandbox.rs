//! Whether Chromium's Windows sandbox can run on this machine.
//!
//! Chromium puts its GPU, utility and renderer processes into a restricted
//! token at Low integrity. On a Windows that refuses to create that token
//! (`CreateRestrictedToken` answers ACCESS_DENIED), every one of those child
//! processes dies with exit code 5, the browser process gives up with "GPU
//! process isn't usable. Goodbye.", and WebView2's environment callback never
//! arrives. The editor then sits blank forever, with nothing on screen to show
//! that anything went wrong.
//!
//! So the app asks Windows the same question Chromium asks, once per run, and
//! turns the sandbox off for the embedded editors when the answer is no. The
//! editors load nothing but the offline bundle that ships inside the
//! executable and a page served from 127.0.0.1, so there is no remote content
//! for the sandbox to contain.
//!
//! `JIANJI_OFFICE_SANDBOX=1` keeps the sandbox on, `=0` turns it off, whatever
//! the probe says.

use std::sync::OnceLock;

/// Chromium's default arguments, which wry passes itself. A builder given
/// extra arguments has to repeat these to keep the same behaviour.
const WRY_DEFAULT_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// The arguments the editors run with when the sandbox cannot be used.
pub fn no_sandbox_args() -> String {
    format!("--no-sandbox {WRY_DEFAULT_ARGS}")
}

/// Whether the embedded editors run with Chromium's sandbox.
pub fn sandbox_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let answer = match std::env::var("JIANJI_OFFICE_SANDBOX").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => probe(),
        };
        crate::office::diag(&format!(
            "editor sandbox {}",
            if answer { "on" } else { "off (this Windows refuses a restricted token)" }
        ));
        answer
    })
}

/// Asks Windows for the restricted token Chromium's sandbox is built on.
///
/// The probe is the same two calls Chromium's sandbox broker makes: a
/// restricted token, and Low integrity on it.
#[cfg(windows)]
fn probe() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        AllocateAndInitializeSid, CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, SID_AND_ATTRIBUTES,
        SID_IDENTIFIER_AUTHORITY, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// SECURITY_MANDATORY_LOW_RID: the Low integrity level the sandbox uses.
    const LOW_RID: u32 = 0x1000;
    /// SECURITY_MANDATORY_LABEL_AUTHORITY.
    const LABEL_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 16];

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut restricted: HANDLE = std::ptr::null_mut();
        let made = CreateRestrictedToken(
            token,
            DISABLE_MAX_PRIVILEGE,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            &mut restricted,
        ) != 0;
        let mut low = false;
        if made {
            let authority = SID_IDENTIFIER_AUTHORITY { Value: LABEL_AUTHORITY };
            let mut sid: windows_sys::Win32::Security::PSID = std::ptr::null_mut();
            if AllocateAndInitializeSid(
                &authority, 1, LOW_RID, 0, 0, 0, 0, 0, 0, 0, &mut sid,
            ) != 0 {
                let label = TOKEN_MANDATORY_LABEL {
                    Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 },
                };
                low = SetTokenInformation(
                    restricted,
                    TokenIntegrityLevel,
                    &label as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32,
                ) != 0;
            }
            let _ = CloseHandle(restricted);
        }
        let _ = CloseHandle(token);
        low
    }
}

#[cfg(not(windows))]
fn probe() -> bool {
    true
}
