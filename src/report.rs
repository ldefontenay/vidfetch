//! Help, Report a problem: by email, by an email to paste elsewhere, or on
//! GitHub, with headings to write under. BlisStudio's (same author), whose
//! user asked for it here (milestone 13 test, section 5).

use windows::Win32::Foundation::HWND;

use crate::downloads::{browse, copy};
use crate::message::{self, ReportBy};
use crate::ui::say;

/// Where reports go by email: the address BlisStudio gives for its own.
const EMAIL: &str = "laurentd@gmail.com";
const SUBJECT: &str = "VidFetch: problem or suggestion";
const NEW_ISSUE: &str = "https://github.com/ldefontenay/vidfetch/issues/new";

/// What a report starts with: headings to write under, and the versions.
/// Nothing else goes in, as reports on GitHub are public.
fn body(windows: &str) -> String {
    format!(
        "What I was doing, step by step:\n\n\n\
         What happened:\n\n\n\
         What I expected:\n\n\n\
         My screen reader, if I use one:\n\n\n\
         VidFetch {}, Windows {windows}\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// `text` for a web or mailto address. Spaces go as %20: a plus sign would
/// be shown as one in an email.
fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn page(windows: &str) -> String {
    format!("{NEW_ISSUE}?body={}", percent(&body(windows)))
}

fn mailto(windows: &str) -> String {
    format!(
        "mailto:{EMAIL}?subject={}&body={}",
        percent(SUBJECT),
        percent(&body(windows).replace('\n', "\r\n"))
    )
}

/// The same, to paste into an email on a website: the address first.
fn to_paste(windows: &str) -> String {
    format!("To: {EMAIL}\nSubject: {SUBJECT}\n\n{}", body(windows)).replace('\n', "\r\n")
}

/// Windows' build number, such as "build 26200": 10 and 11 both call
/// themselves 10 in the same place.
fn windows_build() -> String {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 32];
    let mut len = std::mem::size_of_val(&buf) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuild"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if read.is_err() {
        return "version not known".into();
    }
    let n = (len as usize / 2).saturating_sub(1).min(buf.len());
    format!("build {}", String::from_utf16_lossy(&buf[..n]))
}

/// Asks how, from `hwnd`, then opens or copies the report; nothing is sent.
pub fn report(hwnd: HWND) {
    let windows = windows_build();
    let text = format!(
        "There are three ways to report a problem or make a suggestion to the developer.\n\nWrite \
         an email opens a new message in your email program, already addressed, with a few \
         headings to guide you. Only the developer will see your message and your address, and \
         can reply to you.\n\nCopy for an email is for webmail, such as Gmail in your browser. It \
         copies the address, {EMAIL}, and the headings, ready to paste into a new message.\n\nUse \
         GitHub opens the report page in your browser. This requires a free GitHub account, and \
         your report will be public.\n\nThe only details filled in for you are the VidFetch \
         version, {}, and the Windows version, {windows}. Nothing is sent until you choose to \
         send it.",
        env!("CARGO_PKG_VERSION")
    );
    let copied = |said: &str| {
        if copy(hwnd, &to_paste(&windows)) {
            say(hwnd, said);
        } else {
            say(
                hwnd,
                "The clipboard is in use by another program. Please try again.",
            );
        }
    };
    match message::report_how(hwnd, &text) {
        None => say(hwnd, "Report cancelled."),
        Some(ReportBy::Email) if browse(&mailto(&windows)) => {
            say(hwnd, "Opening a new message in your email program.")
        }
        Some(ReportBy::Email) => copied(&format!(
            "No email program is set up on this computer. The address, {EMAIL}, and the headings \
             have been copied instead, ready to paste into a new message."
        )),
        Some(ReportBy::Copy) => copied(&format!(
            "Copied. Paste the text into a new message to \
            {EMAIL}."
        )),
        Some(ReportBy::GitHub) if browse(&page(&windows)) => {
            say(hwnd, "Opening the report page in your browser.")
        }
        Some(ReportBy::GitHub) => say(hwnd, "Your browser could not be opened."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_encoded_whole() {
        let m = mailto("build 1");
        assert!(m.starts_with(&format!("mailto:{EMAIL}?subject=VidFetch%3A%20problem")));
        assert!(m.contains("What%20happened%3A%0D%0A"));
        assert!(!m.contains(' ') && !m.contains('+'));
        assert!(page("build 1").contains("body=What%20I%20was%20doing%2C"));
        assert!(to_paste("build 1").ends_with("Windows build 1\r\n"));
    }

    #[test]
    fn windows_says_its_build() {
        assert!(windows_build().starts_with("build 1") || windows_build().starts_with("build 2"));
    }
}
