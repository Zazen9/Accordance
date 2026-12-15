//! Windows notification area icon, on its own thread with a hidden window.

use super::{is_registered, set_focused, set_registered};
use blitz_shell::{TrayCommand, Window, send_tray_command};
use std::{
    ptr::{null, null_mut},
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
            NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4,
            NOTIFYICONDATAW, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW,
            DefWindowProcW, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
            GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_SHARED, LoadIconW, LoadImageW,
            MF_STRING, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
            SM_CYSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
            TrackPopupMenu, TranslateMessage, WM_APP, WM_CONTEXTMENU, WM_NULL, WNDCLASSW, WS_POPUP,
        },
    },
};

const ICON_ID: u32 = 1;
/// the app icon's resource number, from `build.rs`
const ICON_RESOURCE: usize = 1;
const TRAY_EVENT: u32 = WM_APP + 1;
const CHAT_ALERT: u32 = WM_APP + 2;
/// From another process: show the window (a second launch) or quit (the installer,
/// before replacing the files; `packaging/windows/accordance.nsi` posts 0x8004).
/// Fixed numbers, since the window class name is what identifies Accordance.
const SHOW_REQUEST: u32 = WM_APP + 3;
const QUIT_REQUEST: u32 = WM_APP + 4;
const CLASS: &str = "AccordanceTray";
/// not in windows-sys: `NIN_SELECT` by keyboard
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const SHOW: usize = 1;
const QUIT: usize = 2;

/// the hidden window, for messages from the UI thread
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// the message Explorer sends every window when it starts again
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

pub fn minimize_on_close(window: &Window) -> bool {
    if !is_registered() {
        return false;
    }
    set_focused(false);
    window.set_visible(false);
    true
}

pub(super) fn notify(kind: super::AlertKind) {
    let window = WINDOW.load(Ordering::Acquire) as HWND;
    if !window.is_null() {
        // SAFETY: posting to a window that is gone only fails
        unsafe {
            PostMessageW(
                window,
                CHAT_ALERT,
                usize::from(matches!(kind, super::AlertKind::Mention)),
                0,
            )
        };
    }
}

/// Asks the Accordance already running for this user to show its window.
pub fn show_running_instance() {
    let class = wide(CLASS);
    // SAFETY: the string outlives the call; posting to a window that is gone only fails
    unsafe {
        let window = FindWindowW(class.as_ptr(), null());
        if window.is_null() {
            eprintln!("Accordance is already running but has no tray window");
        } else {
            // this launch may bring a window forward; pass that right on
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(window, SHOW_REQUEST, 0, 0);
        }
    }
}

pub fn start() {
    if let Err(error) = std::thread::Builder::new()
        .name("accordance-tray".to_owned())
        .spawn(|| {
            if !run() {
                eprintln!(
                    "System tray unavailable: {}",
                    std::io::Error::last_os_error()
                );
            }
            set_registered(false);
        })
    {
        eprintln!("Could not start system tray: {error}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// copies `text` in, cut to fit with its closing zero
fn fill(target: &mut [u16], text: &str) {
    let room = target.len() - 1;
    for (slot, unit) in target[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
}

/// serves the icon until the thread's message loop ends; false if it could not start
fn run() -> bool {
    let class = wide(CLASS);
    let taskbar_created = wide("TaskbarCreated");

    // SAFETY: the strings outlive the calls, and the window stays on this thread
    unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(taskbar_created.as_ptr()));
        let instance = GetModuleHandleW(null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&definition) == 0 {
            return false;
        }
        // never shown. A message-only window would miss Explorer's restart broadcast
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return false;
        }
        WINDOW.store(window as isize, Ordering::Release);
        add(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    true
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// the app's own icon, or the system's plain one if it was built without
unsafe fn icon() -> HICON {
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            ICON_RESOURCE as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        if icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    }
}

unsafe fn add(window: HWND) {
    let mut data = data(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = TRAY_EVENT;
    fill(&mut data.szTip, "Accordance");

    unsafe {
        data.hIcon = icon();
        // Explorer can be too busy to answer, as while signing in to Windows
        let mut added = false;
        for _ in 0..5 {
            added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
            if added {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        if added && Shell_NotifyIconW(NIM_SETVERSION, &data) == 0 {
            // without it the clicks would not be understood
            Shell_NotifyIconW(NIM_DELETE, &data);
            added = false;
        }
        if !added {
            eprintln!("Could not add the system tray icon");
        }
        set_registered(added);
    }
}

unsafe fn show_menu(window: HWND, x: i32, y: i32) {
    let show_label = wide("Show Accordance");
    let quit_label = wide("Quit Accordance");

    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, SHOW, show_label.as_ptr());
        AppendMenuW(menu, MF_STRING, QUIT, quit_label.as_ptr());
        // in front, so that clicking elsewhere closes the menu
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            x,
            y,
            0,
            window,
            null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);

        match chosen as usize {
            SHOW => send_tray_command(TrayCommand::Show),
            QUIT => quit(window),
            _ => {}
        }
    }
}

unsafe fn quit(window: HWND) {
    // else the icon stays until the pointer passes over it
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data(window)) };
    crate::exit::quit();
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            TRAY_EVENT => {
                match (lparam & 0xffff) as u32 {
                    NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                        send_tray_command(TrayCommand::Show);
                    }
                    WM_CONTEXTMENU => {
                        let mut point = POINT {
                            x: i32::from(wparam as u16 as i16),
                            y: i32::from((wparam >> 16) as u16 as i16),
                        };
                        if point.x == -1 && point.y == -1 {
                            GetCursorPos(&mut point);
                        }
                        show_menu(window, point.x, point.y);
                    }
                    _ => {}
                }
                0
            }
            SHOW_REQUEST => {
                send_tray_command(TrayCommand::Show);
                0
            }
            QUIT_REQUEST => {
                quit(window);
                0
            }
            CHAT_ALERT => {
                if is_registered() && !super::is_focused() {
                    let mut data = data(window);
                    data.uFlags = NIF_INFO;
                    data.dwInfoFlags = NIIF_INFO;
                    let kind = if wparam == 1 {
                        super::AlertKind::Mention
                    } else {
                        super::AlertKind::DirectMessage
                    };
                    fill(&mut data.szInfoTitle, kind.title());
                    fill(&mut data.szInfo, "Open Accordance to read it.");
                    Shell_NotifyIconW(NIM_MODIFY, &data);
                }
                0
            }
            _ if Some(&message) == TASKBAR_CREATED.get() && message != 0 => {
                // also sent when the display scale changes, with the icon still there
                Shell_NotifyIconW(NIM_DELETE, &data(window));
                add(window);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_to_fit_with_a_closing_zero() {
        let mut target = [0u16; 4];
        fill(&mut target, "abcdef");
        assert_eq!(target, [97, 98, 99, 0]);
    }
}
