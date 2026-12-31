//! The keyboard's own play, pause, next, previous and stop keys, and a
//! headset's buttons, while VidFetch has something playing. From BlisStudio's
//! mediakeys.rs (same author).
//!
//! They come through Windows' media controls rather than hotkeys: Windows
//! then decides which program they are for, so a music player keeps them while
//! VidFetch plays nothing, and a Bluetooth headset works too.

use std::cell::RefCell;

use windows::core::{factory, Result, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted to the main window when one is pressed: WPARAM is one of these.
pub const WM_MEDIA_KEY: u32 = WM_APP + 43;
pub const PLAY: usize = 0;
pub const PAUSE: usize = 1;
pub const STOP: usize = 2;
pub const NEXT: usize = 3;
pub const PREVIOUS: usize = 4;

struct Keys {
    controls: SystemMediaTransportControls,
    /// What Windows was last told: the name, and whether it is playing.
    /// None: that nothing plays.
    told: Option<(String, bool)>,
}

thread_local! {
    static KEYS: RefCell<Option<Keys>> = const { RefCell::new(None) };
}

/// Windows' media controls for VidFetch's main window.
fn controls(main: HWND) -> Result<SystemMediaTransportControls> {
    let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let c: SystemMediaTransportControls = unsafe { interop.GetForWindow(main)? };
    c.SetIsPlayEnabled(true)?;
    c.SetIsPauseEnabled(true)?;
    c.SetIsStopEnabled(true)?;
    c.SetIsNextEnabled(true)?;
    c.SetIsPreviousEnabled(true)?;
    let to = main.0 as isize;
    // Called on a thread of Windows' own, so it only posts.
    c.ButtonPressed(&TypedEventHandler::<
        SystemMediaTransportControls,
        SystemMediaTransportControlsButtonPressedEventArgs,
    >::new(move |_, args| {
        let Some(args) = args.as_ref() else {
            return Ok(());
        };
        let key = match args.Button()? {
            SystemMediaTransportControlsButton::Play => PLAY,
            SystemMediaTransportControlsButton::Pause => PAUSE,
            SystemMediaTransportControlsButton::Stop => STOP,
            SystemMediaTransportControlsButton::Next => NEXT,
            SystemMediaTransportControlsButton::Previous => PREVIOUS,
            _ => return Ok(()),
        };
        unsafe {
            PostMessageW(
                Some(HWND(to as *mut _)),
                WM_MEDIA_KEY,
                WPARAM(key),
                LPARAM(0),
            )
        }
    }))?;
    Ok(c)
}

/// Tells Windows what VidFetch is playing: the name and whether it
/// is playing or paused, or None once nothing plays, when the keys go to
/// other programs again. Quick when nothing has changed. If Windows will not
/// have it, the keys do nothing here, and nothing else is lost.
pub fn now(main: HWND, what: Option<(&str, bool)>) {
    KEYS.with(|k| {
        let Ok(mut k) = k.try_borrow_mut() else {
            return;
        };
        if k.is_none() {
            if what.is_none() {
                return;
            }
            let Ok(controls) = controls(main) else {
                return;
            };
            *k = Some(Keys {
                controls,
                told: None,
            });
        }
        let Some(k) = k.as_mut() else { return };
        if k.told.as_ref().map(|(n, p)| (n.as_str(), *p)) == what {
            return;
        }
        let same_name = matches!((&k.told, what), (Some((a, _)), Some((b, _))) if a == b);
        let _ = tell(&k.controls, what, !same_name);
        k.told = what.map(|(n, p)| (n.to_string(), p));
    });
}

fn tell(c: &SystemMediaTransportControls, what: Option<(&str, bool)>, renamed: bool) -> Result<()> {
    let Some((name, playing)) = what else {
        c.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
        return c.SetIsEnabled(false);
    };
    c.SetIsEnabled(true)?;
    if renamed {
        let shown = c.DisplayUpdater()?;
        shown.SetType(MediaPlaybackType::Music)?;
        shown.MusicProperties()?.SetTitle(&HSTRING::from(name))?;
        shown.Update()?;
    }
    c.SetPlaybackStatus(if playing {
        MediaPlaybackStatus::Playing
    } else {
        MediaPlaybackStatus::Paused
    })
}
