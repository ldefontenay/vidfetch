//! Help, Report a problem: by email, by an email to paste elsewhere, or on
//! GitHub, with headings to write under. BlisStudio's (same author), whose
//! user asked for it here (milestone 13 test, section 5).

use windows::Win32::Foundation::HWND;

use crate::downloads::{browse, copy};
use crate::message::{self, ReportBy};
use crate::ui::say;

/// Where reports go by email: the address BlisStudio gives for its own.
const EMAIL: &str = "laurentd@gmail.com";
const SUBJECT: &str = "VidFetch: a problem or an idea";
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
        "Tell the person who makes VidFetch about a problem, or an idea. There are three ways:\n\n\
         Write an email opens a new email in your email program, with the address and some \
         headings to write under. Your email address is seen only by the person who makes \
         VidFetch, who can write back to you.\n\n\
         Copy for an email is for when you read your email on a website. It copies the address, \
         {EMAIL}, and the headings, for you to paste into a new email there.\n\n\
         Use GitHub opens a page in your web browser. It needs a GitHub account, which is free, \
         and anyone can read what you write.\n\n\
         VidFetch fills in only its own version, {}, and your version of Windows, {windows}. \
         Nothing is sent until you send it.",
        env!("CARGO_PKG_VERSION")
    );
    let copied = |said: &str| {
        if copy(hwnd, &to_paste(&windows)) {
            say(hwnd, said);
        } else {
            say(
                hwnd,
                "Windows would not let VidFetch use the clipboard. Try again.",
            );
        }
    };
    match message::report_how(hwnd, &text) {
        None => say(hwnd, "No report made."),
        Some(ReportBy::Email) if browse(&mailto(&windows)) => {
            say(hwnd, "A new email is opening in your email program.")
        }
        Some(ReportBy::Email) => copied(&format!(
            "Windows has no email program set up, so the address, {EMAIL}, and the headings are \
             copied instead. Paste them into a new email."
        )),
        Some(ReportBy::Copy) => copied(&format!("Copied. Paste it into a new email to {EMAIL}.")),
        Some(ReportBy::GitHub) if browse(&page(&windows)) => {
            say(hwnd, "The report page is open in your web browser.")
        }
        Some(ReportBy::GitHub) => say(hwnd, "Windows could not open the browser."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_encoded_whole() {
        let m = mailto("build 1");
        assert!(m.starts_with(&format!("mailto:{EMAIL}?subject=VidFetch%3A%20a%20problem")));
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
