//! Hears Alt+Tab (ADR 0013), Win+1 to 9 and Win+T (ADR 0016), and Win+Space and Alt+Shift
//! (ADR 0019) before Windows does. The one place that is called for every key; nothing about a key leaves it but
//! [`Taken`] and [`KeyUse`](crate::input::KeyUse).

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use domain::chord::{self, Chord};
use domain::shortcuts::{self, Shortcut, Shortcuts};
use domain::switching::{Command, Key, Stroke, Switching};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_0, VK_1, VK_9, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LCONTROL,
    VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_Q, VK_RCONTROL, VK_RETURN, VK_RIGHT,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_T, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_UP, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_QUIT,
};
use windows::core::PCWSTR;

use crate::error::Context;
use crate::window::{Waker, WindowRef};
use crate::{Error, Result, input, install};

/// How long the commands may wait for the window's thread before new switches go to Windows.
const PATIENCE: Duration = Duration::from_millis(500);

/// Which keys are taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Alt+Tab, and what is pressed until Alt is let go.
    pub switching: bool,
    /// Win+1 to 9 and Win+T.
    pub shortcuts: bool,
    /// Win+Space.
    pub layouts: bool,
    /// What Windows itself takes for the next layout besides.
    pub layout_chord: Option<LayoutChord>,
}

/// The two keys that turn to the next layout when nothing else is pressed with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutChord {
    /// The left Alt.
    AltShift,
    CtrlShift,
}

impl LayoutChord {
    /// The one chosen in Windows' settings, under "Input language hot keys".
    #[must_use]
    pub fn chosen() -> Option<Self> {
        Self::from_setting(
            install::read_string(r"Keyboard Layout\Toggle", "Language Hotkey").as_deref(),
        )
    }

    /// Windows writes nothing until the user has changed it.
    fn from_setting(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("1") => Some(Self::AltShift),
            Some("2") => Some(Self::CtrlShift),
            Some(_) => None,
        }
    }

    fn key(self) -> VIRTUAL_KEY {
        match self {
            Self::AltShift => VK_LMENU,
            Self::CtrlShift => VK_CONTROL,
        }
    }

    fn has(self, key: VIRTUAL_KEY) -> bool {
        (key == VK_LMENU) == (self == Self::AltShift)
    }

    /// The modifiers that make it another combination.
    fn others(self) -> [VIRTUAL_KEY; 4] {
        let other = match self {
            Self::AltShift => VK_CONTROL,
            Self::CtrlShift => VK_LMENU,
        };
        [other, VK_RMENU, VK_LWIN, VK_RWIN]
    }
}

/// What was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Switch(Command),
    Shortcut(Shortcut),
}

/// Takes keys and wakes a window with what was pressed. Of every key it tells the window what an
/// [`input::KeyWatch`] would, which cannot be alive at the same time. Stops when dropped.
#[derive(Debug)]
pub struct TakenKeys {
    wanted: Wanted,
    taken: Receiver<Taken>,
    shared: Arc<Shared>,
    thread: u32,
    running: Option<JoinHandle<()>>,
}

#[derive(Debug, Default)]
struct Shared {
    /// The switch ended other than by a key.
    ended: AtomicBool,
    /// When the oldest one not read yet was given, in ticks; 0 for none.
    waiting: AtomicU64,
}

impl TakenKeys {
    pub fn new(window: WindowRef, wanted: Wanted) -> Result<Self> {
        let (sender, taken) = channel();
        let shared = Arc::new(Shared::default());
        let listener = Listener {
            switching: wanted.switching.then(Switching::default),
            shortcuts: (wanted.shortcuts || wanted.layouts)
                .then(|| Shortcuts::new(wanted.shortcuts, wanted.layouts)),
            chord: wanted.layout_chord.map(|keys| (keys, Chord::default())),
            sender,
            waker: window.waker(),
            shared: Arc::clone(&shared),
        };
        let (started, start) = channel();
        let running = std::thread::Builder::new()
            .name("taken keys".into())
            .spawn(move || listen(listener, &started))
            .map_err(|_| Error::last("start the thread for the keys"))?;
        let thread = start
            .recv()
            .unwrap_or_else(|_| Err(Error::last("listen for the keys")))?;
        Ok(Self {
            wanted,
            taken,
            shared,
            thread,
            running: Some(running),
        })
    }

    #[must_use]
    pub fn wanted(&self) -> Wanted {
        self.wanted
    }

    /// What was pressed since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<Taken> {
        self.shared.waiting.store(0, Ordering::Release);
        self.taken.try_iter().collect()
    }

    /// The switch ended other than by a key; the next key that comes is not for it.
    pub fn end(&self) {
        self.shared.ended.store(true, Ordering::Release);
    }
}

impl Drop for TakenKeys {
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
    switching: Option<Switching>,
    shortcuts: Option<Shortcuts>,
    chord: Option<(LayoutChord, Chord)>,
    sender: Sender<Taken>,
    waker: Waker,
    shared: Arc<Shared>,
}

impl Listener {
    /// Returns whether the key is taken from everyone else.
    fn hear(&mut self, event: &KBDLLHOOKSTRUCT) -> bool {
        let key = VIRTUAL_KEY(event.vkCode as u16);
        if let Some(used) = input::classify(key, event.flags.contains(LLKHF_UP)) {
            self.waker.key_used(used);
        }
        if let Some((keys, chord)) = &mut self.chord
            && let Some(stroke) = chord_stroke(event, *keys)
            && chord.stroke(stroke, self.shared.is_ready())
        {
            // The keys themselves pass. With a key in between Windows takes them for a longer
            // combination and does not turn as well.
            input::send_no_key();
            let turn = Shortcut::Layout { forward: true };
            self.pass_on(Some(Taken::Shortcut(turn)));
        }
        if let Some(keys) = &mut self.shortcuts
            && let Some(stroke) = shortcut_stroke(event)
        {
            let answer = keys.stroke(stroke, self.shared.is_ready());
            if answer.taken && stroke.down {
                // Explorer hears the Windows key go down and up. With nothing in between that
                // opens the Start menu.
                input::send_no_key();
            }
            self.pass_on(answer.shortcut.map(Taken::Shortcut));
            return answer.taken;
        }
        let Some(keys) = &mut self.switching else {
            return false;
        };
        if self.shared.ended.swap(false, Ordering::AcqRel) {
            keys.end();
        }
        let stroke = stroke(event);
        let answer = keys.stroke(stroke, self.shared.is_ready());
        if answer.taken && stroke.key == Key::Tab && stroke.down {
            // The program in front hears Alt go down and up. With nothing in between that
            // opens its menu.
            input::send_no_key();
        }
        self.pass_on(answer.command.map(Taken::Switch));
        answer.taken
    }

    fn pass_on(&self, taken: Option<Taken>) {
        let Some(taken) = taken else {
            return;
        };
        let waiting = &self.shared.waiting;
        let _ = waiting.compare_exchange(0, ticks(), Ordering::AcqRel, Ordering::Acquire);
        if self.sender.send(taken).is_ok() {
            self.waker.wake();
        }
    }
}

impl Shared {
    /// Whether the window's thread keeps up.
    fn is_ready(&self) -> bool {
        let waiting = self.waiting.load(Ordering::Acquire);
        waiting == 0 || ticks().saturating_sub(waiting) < PATIENCE.as_millis() as u64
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
        .context("listen for the keys")
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code and kind of hook `lparam` points to this structure during the
        // call.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let taken = LISTENER.with(|slot| {
            slot.try_borrow_mut()
                .ok()
                .and_then(|mut listener| listener.as_mut().map(|listener| listener.hear(key)))
                .unwrap_or_default()
        });
        if taken {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the arguments on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// `None` for the key that means nothing.
fn chord_stroke(event: &KBDLLHOOKSTRUCT, keys: LayoutChord) -> Option<chord::Stroke> {
    let code = VIRTUAL_KEY(event.vkCode as u16);
    if code == input::NO_KEY {
        return None;
    }
    let hold = keys.key();
    let (key, partner) = match code {
        VK_LSHIFT | VK_RSHIFT => (chord::Key::Shift, Some(hold)),
        // AltGr is the right Alt, and types.
        VK_LMENU | VK_LCONTROL | VK_RCONTROL if keys.has(code) => {
            (chord::Key::Hold, Some(VK_SHIFT))
        }
        _ => (chord::Key::Other, None),
    };
    let down = !event.flags.contains(LLKHF_UP);
    // Asked only for the keys of the chord going down, so other keys cost next to nothing.
    let asked = partner.filter(|_| down);
    Some(chord::Stroke {
        key,
        down,
        again: asked.is_some() && is_held(code),
        partner: asked.is_some_and(is_held),
        other: asked.is_some() && keys.others().into_iter().any(is_held),
    })
}

/// `None` for a key that is in no shortcut.
fn shortcut_stroke(event: &KBDLLHOOKSTRUCT) -> Option<shortcuts::Stroke> {
    const DIGITS: std::ops::RangeInclusive<u16> = VK_1.0..=VK_9.0;
    let key = match event.vkCode as u16 {
        code if DIGITS.contains(&code) => shortcuts::Key::Digit((code - VK_0.0) as u8),
        code if code == VK_T.0 => shortcuts::Key::T,
        code if code == VK_SPACE.0 => shortcuts::Key::Space,
        _ => return None,
    };
    let windows = windows_held();
    Some(shortcuts::Stroke {
        key,
        down: !event.flags.contains(LLKHF_UP),
        windows,
        shift: windows && is_held(VK_SHIFT),
        other: windows && [VK_CONTROL, VK_MENU].into_iter().any(is_held),
    })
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

/// Whether a Windows key is held.
#[must_use]
pub fn windows_held() -> bool {
    [VK_LWIN, VK_RWIN].into_iter().any(is_held)
}

/// Whether a key is held that the layouts are turned through with.
#[must_use]
pub fn layout_key_held() -> bool {
    windows_held() || [VK_LMENU, VK_CONTROL].into_iter().any(is_held)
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
    fn only_digits_t_and_space_are_in_shortcuts() {
        for code in 0..=0xFF {
            let key = shortcut_stroke(&event(VIRTUAL_KEY(code), LLKHF_UP)).map(|s| s.key);
            let expected = match code {
                0x31..=0x39 => Some(shortcuts::Key::Digit((code - 0x30) as u8)),
                0x54 => Some(shortcuts::Key::T),
                0x20 => Some(shortcuts::Key::Space),
                _ => None,
            };
            assert_eq!(key, expected);
        }
    }

    #[test]
    fn the_chord_is_the_one_chosen_in_windows() {
        let chosen = LayoutChord::from_setting;
        assert_eq!(chosen(None), Some(LayoutChord::AltShift));
        assert_eq!(chosen(Some("1")), Some(LayoutChord::AltShift));
        assert_eq!(chosen(Some("2")), Some(LayoutChord::CtrlShift));
        // None, and the key under Esc.
        assert_eq!([chosen(Some("3")), chosen(Some("4"))], [None, None]);
    }

    #[test]
    fn only_the_keys_of_the_chord_are_told_apart() {
        let key = |code, chord| chord_stroke(&event(code, LLKHF_UP), chord).map(|s| s.key);
        for (chord, holds) in [
            (LayoutChord::AltShift, vec![VK_LMENU]),
            (LayoutChord::CtrlShift, vec![VK_LCONTROL, VK_RCONTROL]),
        ] {
            for code in (0..=0xFF).map(VIRTUAL_KEY) {
                let expected = match code {
                    input::NO_KEY => None,
                    VK_LSHIFT | VK_RSHIFT => Some(chord::Key::Shift),
                    _ if holds.contains(&code) => Some(chord::Key::Hold),
                    _ => Some(chord::Key::Other),
                };
                assert_eq!(key(code, chord), expected);
            }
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
