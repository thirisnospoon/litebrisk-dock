//! Hears Alt+Tab before Windows does (ADR 0013). The one place that is called for every key;
//! nothing about a key leaves it but the commands of [`domain::switching`].

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use domain::switching::{Answer, Command, Key, Stroke, Switching};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LMENU, VK_LWIN,
    VK_MENU, VK_Q, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_UP, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_QUIT,
};
use windows::core::PCWSTR;

use crate::error::Context;
use crate::window::{Waker, WindowRef};
use crate::{Error, Result, input};

/// How long the commands may wait for the window's thread before new switches go to Windows.
const PATIENCE: Duration = Duration::from_millis(500);

/// Takes Alt+Tab and wakes a window with what was pressed. Stops when dropped.
#[derive(Debug)]
pub struct SwitchKeys {
    commands: Receiver<Command>,
    shared: Arc<Shared>,
    thread: u32,
    running: Option<JoinHandle<()>>,
}

#[derive(Debug, Default)]
struct Shared {
    /// The switch ended other than by a key.
    ended: AtomicBool,
    /// When the oldest command not taken yet was given, in ticks; 0 for none.
    waiting: AtomicU64,
}

impl SwitchKeys {
    pub fn new(window: WindowRef) -> Result<Self> {
        let (sender, commands) = channel();
        let shared = Arc::new(Shared::default());
        let listener = Listener {
            keys: Switching::default(),
            sender,
            waker: window.waker(),
            shared: Arc::clone(&shared),
        };
        let (started, start) = channel();
        let running = std::thread::Builder::new()
            .name("switch keys".into())
            .spawn(move || listen(listener, &started))
            .map_err(|_| Error::last("start the thread for Alt+Tab"))?;
        let thread = start
            .recv()
            .unwrap_or_else(|_| Err(Error::last("listen for Alt+Tab")))?;
        Ok(Self {
            commands,
            shared,
            thread,
            running: Some(running),
        })
    }

    /// What was pressed since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<Command> {
        self.shared.waiting.store(0, Ordering::Release);
        self.commands.try_iter().collect()
    }

    /// The switch ended other than by a key; the next key that comes is not for it.
    pub fn end(&self) {
        self.shared.ended.store(true, Ordering::Release);
    }
}

impl Drop for SwitchKeys {
    fn drop(&mut self) {
        // SAFETY: the thread made its message queue before it gave its id, and it runs until
        // this message.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(running) = self.running.take() {
            let _ = running.join();
        }
    }
}

struct Listener {
    keys: Switching,
    sender: Sender<Command>,
    waker: Waker,
    shared: Arc<Shared>,
}

impl Listener {
    fn hear(&mut self, stroke: Stroke) -> Answer {
        if self.shared.ended.swap(false, Ordering::AcqRel) {
            self.keys.end();
        }
        let now = ticks();
        let waiting = self.shared.waiting.load(Ordering::Acquire);
        let ready = waiting == 0 || now.saturating_sub(waiting) < PATIENCE.as_millis() as u64;
        let answer = self.keys.stroke(stroke, ready);
        if let Some(command) = answer.command {
            if waiting == 0 {
                self.shared.waiting.store(now, Ordering::Release);
            }
            if self.sender.send(command).is_ok() {
                self.waker.wake();
            }
        }
        answer
    }
}

fn ticks() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }.max(1)
}

thread_local! {
    /// Windows calls the hook on the thread that set it and gives it no data of its own.
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

struct Hook(HHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: set by this thread and removed once.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

/// Sets the hook and waits. Reports the thread's id, or why there is no hook.
fn listen(listener: Listener, started: &Sender<Result<u32>>) {
    let mut message = MSG::default();
    // SAFETY: a valid out pointer; this makes the thread's message queue.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    // Every key in the session waits for this thread, so it goes before others.
    // SAFETY: no arguments; the pseudo handle needs no closing.
    let this = unsafe { GetCurrentThread() };
    // SAFETY: the handle of this thread. Refused, the thread keeps its usual priority.
    let _ = unsafe { SetThreadPriority(this, THREAD_PRIORITY_TIME_CRITICAL) };
    LISTENER.with(|slot| *slot.borrow_mut() = Some(listener));
    let hook = match set_hook() {
        Ok(hook) => hook,
        Err(error) => {
            let _ = started.send(Err(error));
            return;
        }
    };
    // SAFETY: no arguments.
    let _ = started.send(Ok(unsafe { GetCurrentThreadId() }));
    // The hook is called inside this wait. 0 is WM_QUIT, -1 an error.
    // SAFETY: a valid out pointer; messages of this thread only.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {}
    drop(hook);
}

fn set_hook() -> Result<Hook> {
    // SAFETY: a null name gives this executable's module; nothing is freed.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.context("find the module")?;
    // SAFETY: `on_key` has the signature of this kind of hook, and lives as long as the module.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0) }
        .map(Hook)
        .context("listen for Alt+Tab")
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code and kind of hook `lparam` points to this structure during the
        // call.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let stroke = stroke(key);
        let answer = LISTENER.with(|slot| {
            slot.try_borrow_mut()
                .ok()
                .and_then(|mut listener| listener.as_mut().map(|l| l.hear(stroke)))
                .unwrap_or_default()
        });
        if answer.taken && stroke.key == Key::Tab && stroke.down {
            // The program in front hears Alt go down and up. With nothing in between that
            // opens its menu.
            input::send_no_key();
        }
        if answer.taken {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the arguments on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn stroke(event: &KBDLLHOOKSTRUCT) -> Stroke {
    let key = match VIRTUAL_KEY(event.vkCode as u16) {
        VK_TAB => Key::Tab,
        VK_MENU | VK_LMENU | VK_RMENU => Key::Alt,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_Q => Key::Q,
        _ => Key::Other,
    };
    // Asked only for Tab, so other keys cost next to nothing.
    let tab = key == Key::Tab;
    Stroke {
        key,
        down: !event.flags.contains(LLKHF_UP),
        alt: event.flags.contains(LLKHF_ALTDOWN),
        shift: tab && is_held(VK_SHIFT),
        other: tab && [VK_CONTROL, VK_LWIN, VK_RWIN].into_iter().any(is_held),
    }
}

/// Whether Alt is held, for a release that may not have been heard.
#[must_use]
pub fn alt_held() -> bool {
    is_held(VK_MENU)
}

fn is_held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain value. The sign bit says that the key is down.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT_FLAGS;

    fn event(key: VIRTUAL_KEY, flags: KBDLLHOOKSTRUCT_FLAGS) -> KBDLLHOOKSTRUCT {
        KBDLLHOOKSTRUCT {
            vkCode: u32::from(key.0),
            flags,
            ..Default::default()
        }
    }

    #[test]
    fn only_the_keys_of_the_switcher_are_told_apart() {
        let tab = stroke(&event(VK_TAB, LLKHF_ALTDOWN));
        assert!(tab.key == Key::Tab && tab.down && tab.alt);
        assert!(!stroke(&event(VK_LMENU, LLKHF_UP)).down);
        for code in 0x30..=0x5A {
            let key = stroke(&event(VIRTUAL_KEY(code), LLKHF_ALTDOWN)).key;
            assert_eq!(key == Key::Other, code != VK_Q.0);
        }
    }
}
