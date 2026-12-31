//! Sends the "paste" keystroke to the focused application.
//!
//! - Windows: SendInput, once the keys of the shortcut are released;
//! - macOS: System Events (needs the Accessibility permission);
//! - Linux: xdotool on X11; ydotool, dotool or wtype on Wayland, then xdotool
//!   (XWayland windows only).

use std::thread;
use std::time::Duration;

use serde::Serialize;

/// The keys of the shortcut are still held when it triggers. They would be
/// combined with the simulated ones, and X11 gives every key to the app that
/// registered the shortcut until they are released.
fn wait_for_release(is_held: impl Fn() -> bool) {
    for _ in 0..150 {
        if !is_held() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Backend {
    pub name: &'static str,
    pub available: bool,
    /// Whether it reports its failures and reaches every window.
    pub reliable: bool,
}

#[cfg(target_os = "linux")]
mod system {
    use std::thread;
    use std::time::Duration;

    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;

    use super::{Backend, wait_for_release};
    use crate::platform::{SESSION, Session, find_command, run};

    fn wait_for_x11_keys() {
        let Ok((x11, _)) = x11rb::connect(None) else {
            return;
        };
        wait_for_release(|| {
            let keys = x11.query_keymap().ok().and_then(|c| c.reply().ok());
            keys.is_some_and(|k| k.keys.iter().any(|&bits| bits != 0))
        });
        let _ = x11.flush();
    }

    pub fn backends() -> Vec<Backend> {
        let x11 = *SESSION == Session::X11;
        let names: &[&'static str] = if x11 {
            &["xdotool", "ydotool", "dotool"]
        } else {
            &["ydotool", "dotool", "wtype", "xdotool"]
        };
        let has_display = std::env::var_os("DISPLAY").is_some();
        names
            .iter()
            .map(|&name| Backend {
                name,
                available: find_command(name).is_some() && (name != "xdotool" || has_display),
                reliable: x11 || name != "xdotool",
            })
            .collect()
    }

    pub fn paste() -> Option<&'static str> {
        if *SESSION == Session::Wayland {
            // There, an app cannot know which keys are held
            thread::sleep(Duration::from_millis(150));
        } else {
            wait_for_x11_keys();
        }
        let run = |name, args: &[&str], input| {
            run(name, args, input, Duration::from_secs(2)).is_some_and(|o| o.ok)
        };
        let used = backends()
            .into_iter()
            .filter(|b| b.available)
            .find(|b| match b.name {
                "xdotool" => run("xdotool", &["key", "--clearmodifiers", "ctrl+v"], None),
                // Key codes since ydotool 1.0 (29: left Ctrl, 47: V), names before
                "ydotool" => {
                    run("ydotool", &["key", "29:1", "47:1", "47:0", "29:0"], None)
                        || run("ydotool", &["key", "ctrl+v"], None)
                }
                "dotool" => run("dotool", &[], Some("key ctrl+v\n")),
                "wtype" => run("wtype", &["-M", "ctrl", "-k", "v", "-m", "ctrl"], None),
                _ => false,
            });
        used.map(|b| b.name)
    }

    pub fn is_allowed(_ask: bool) -> bool {
        true
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
    };

    use super::{Backend, wait_for_release};

    pub fn backends() -> Vec<Backend> {
        vec![Backend {
            name: "sendinput",
            available: true,
            reliable: true,
        }]
    }

    fn key(vk: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn paste() -> Option<&'static str> {
        let modifiers = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
        // SAFETY: no pointer involved
        let held = |vk: &u16| unsafe { GetAsyncKeyState(i32::from(*vk)) } < 0;
        wait_for_release(|| modifiers.iter().any(held));
        let inputs = [
            key(VK_CONTROL, 0),
            key(VK_V, 0),
            key(VK_V, KEYEVENTF_KEYUP),
            key(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        let count = inputs.len() as u32;
        // SAFETY: `inputs` holds `count` elements of the given size
        let sent = unsafe { SendInput(count, inputs.as_ptr(), size_of::<INPUT>() as i32) };
        (sent == count).then_some("sendinput")
    }

    pub fn is_allowed(_ask: bool) -> bool {
        true
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::process::Command;
    use std::thread;
    use std::time::Duration;

    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::{CFString, CFStringRef};

    use super::{Backend, wait_for_release};

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        static kAXTrustedCheckOptionPrompt: CFStringRef;
        fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> u8;
        fn CGEventSourceFlagsState(source: i32) -> u64;
    }

    pub fn backends() -> Vec<Backend> {
        vec![Backend {
            name: "osascript",
            available: true,
            reliable: true,
        }]
    }

    /// Whether the app has the Accessibility permission.
    pub fn is_allowed(ask: bool) -> bool {
        // SAFETY: the constant is a valid string, and the dictionary outlives
        // the call
        unsafe {
            let prompt = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let options = CFDictionary::from_CFType_pairs(&[(
                prompt.as_CFType(),
                CFBoolean::from(ask).as_CFType(),
            )]);
            AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) != 0
        }
    }

    pub fn paste() -> Option<&'static str> {
        if !is_allowed(true) {
            return None;
        }
        // Shift, Control, Option and Command
        const MODIFIERS: u64 = 0x1E_0000;
        // SAFETY: no pointer involved; 1 is the state of the keyboard
        wait_for_release(|| unsafe { CGEventSourceFlagsState(1) } & MODIFIERS != 0);
        thread::sleep(Duration::from_millis(30));
        let script = r#"tell application "System Events" to keystroke "v" using command down"#;
        let status = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .status();
        status.is_ok_and(|s| s.success()).then_some("osascript")
    }
}

pub use system::{backends, is_allowed, paste};
