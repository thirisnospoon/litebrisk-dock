//! Whether a program fills a monitor: a game, a film, a presentation (ADR 0012).

use std::cell::RefCell;
use std::marker::PhantomData;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_LOCATIONCHANGE, EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE,
    GetAncestor, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsZoomed, OBJID_WINDOW, PostMessageW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WS_CAPTION, WS_EX_TOPMOST,
};

use crate::apps::{self, WindowId, collect, is_desktop, is_own, shows_on_taskbar};
use crate::geometry::RectPx;
use crate::window::{WM_FRONT_RESIZED, WindowRef};
use crate::{Error, Result};

/// A program's window as it counts here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    bounds: RectPx,
    /// The user is in it, or in a dialog of it.
    front: bool,
    /// Always on top of others, like a small player.
    topmost: bool,
    /// Maximized with a title bar: it fills whatever the taskbar and the dock leave it.
    maximized: bool,
    /// It has a button on the taskbar.
    listed: bool,
}

/// Whether a program fills `monitor` now. `told` is what Explorer said last: it counts only
/// for windows that cannot be told apart by what they are.
#[must_use]
pub fn covers(monitor: RectPx, told: bool) -> bool {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` runs only during the call and receives a pointer to `handles`, which
    // outlives it. A failed enumeration leaves what was collected.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    // SAFETY: no arguments.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: a plain query; without a window in front it gives none.
    let owner = unsafe { GetAncestor(front, GA_ROOTOWNER) };
    let windows: Vec<Shown> = handles
        .into_iter()
        .filter(|&hwnd| {
            // SAFETY: a plain query on a window handle.
            let minimized = unsafe { IsIconic(hwnd) }.as_bool();
            !minimized && !is_own(hwnd) && (hwnd == front || shows_on_taskbar(hwnd))
        })
        .filter(|&hwnd| !is_desktop(hwnd))
        .filter_map(|hwnd| shown(hwnd, hwnd == front || hwnd == owner))
        .collect();
    is_covered(monitor, &windows, told)
}

/// Whether a game has the screen to itself. Nothing can be shown over it, and a window that
/// tries may cost it the screen.
#[must_use]
pub fn is_exclusive() -> bool {
    // SAFETY: no arguments.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|now| now == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn bounds_of(hwnd: HWND) -> Option<RectPx> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; a window that has gone makes the call fail.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(rect.into())
}

/// Whether a window of these bounds reaches all edges of `monitor`.
fn reaches(bounds: RectPx, monitor: RectPx) -> bool {
    bounds.left <= monitor.left
        && bounds.top <= monitor.top
        && bounds.right >= monitor.right
        && bounds.bottom >= monitor.bottom
}

fn shown(hwnd: HWND, front: bool) -> Option<Shown> {
    let bounds = bounds_of(hwnd)?;
    // SAFETY: plain queries on a window handle.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    // SAFETY: as above.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    // SAFETY: as above.
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    Some(Shown {
        bounds,
        front,
        topmost: ex_style & WS_EX_TOPMOST.0 != 0,
        maximized: zoomed && style & WS_CAPTION.0 == WS_CAPTION.0,
        listed: shows_on_taskbar(hwnd),
    })
}

/// `windows` are front to back.
fn is_covered(monitor: RectPx, windows: &[Shown], told: bool) -> bool {
    let fills = |window: &Shown| reaches(window.bounds, monitor) && (!window.maximized || told);
    let mut here = windows
        .iter()
        // Some players and games keep off the taskbar; Explorer still knows them. Anything else
        // that does belongs to another window, as a player's controls to its film.
        .filter(|window| window.listed || (told && fills(window)))
        .filter(|window| fills(window) || monitor.contains(window.bounds.center()));
    // Where the user is decides. When that is another monitor or a panel of Windows, the
    // frontmost window does; what floats over a game does not end it.
    if let Some(front) = here.clone().find(|window| window.front) {
        return fills(front);
    }
    here.find(|window| fills(window) || !window.topmost)
        .is_some_and(fills)
}

/// What a [`FrontWatch`] on this thread follows. A WinEvent callback receives the hook but no
/// user data; it runs on the thread that set the hook.
struct Followed {
    hook: HWINEVENTHOOK,
    front: HWND,
    monitor: RectPx,
    reaches: bool,
    /// Where it was last seen, while not minimized.
    place: Option<RectPx>,
    /// The window told of it.
    target: HWND,
}

thread_local! {
    static FOLLOWED: RefCell<Vec<Followed>> = const { RefCell::new(Vec::new()) };
}

fn place_of(hwnd: HWND) -> Option<RectPx> {
    WindowId::of(hwnd)
        .filter(|&window| !apps::is_minimized(window))
        .and_then(apps::bounds)
}

/// Where a window followed by a [`FrontWatch`] of this thread was last seen before it was
/// minimized.
pub(crate) fn last_place(hwnd: HWND) -> Option<RectPx> {
    FOLLOWED.with_borrow(|followed| followed.iter().find(|f| f.front == hwnd)?.place)
}

/// Reports [`Event::FrontResized`](crate::window::Event::FrontResized) when the window in front
/// begins or ceases to reach all edges of a monitor: browsers and players make a film full
/// screen in the window they have, and Explorer does not always say so.
#[derive(Debug)]
pub struct FrontWatch {
    hook: HWINEVENTHOOK,
    front: HWND,
    monitor: RectPx,
    _not_send: PhantomData<*const ()>,
}

impl FrontWatch {
    /// Follows the window in front now; `None` when that is none or one of this process.
    pub fn new(window: WindowRef, monitor: RectPx) -> Result<Option<Self>> {
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() };
        let mut process = 0;
        // SAFETY: a valid out pointer; no window leaves it 0.
        unsafe { GetWindowThreadProcessId(front, Some(&mut process)) };
        if process == 0 || is_own(front) {
            return Ok(None);
        }
        // SAFETY: the callback is a plain function that stays valid for the process's life; the
        // hook is removed in `Drop`.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(on_move),
                process,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(Error::last("watch the window in front"));
        }
        FOLLOWED.with_borrow_mut(|followed| {
            followed.push(Followed {
                hook,
                front,
                monitor,
                reaches: bounds_of(front).is_some_and(|bounds| reaches(bounds, monitor)),
                place: place_of(front),
                target: window.hwnd(),
            });
        });
        Ok(Some(Self {
            hook,
            front,
            monitor,
            _not_send: PhantomData,
        }))
    }

    /// Whether this still follows the window in front, on this monitor.
    #[must_use]
    pub fn is_current(&self, monitor: RectPx) -> bool {
        // SAFETY: no arguments.
        self.front == unsafe { GetForegroundWindow() } && self.monitor == monitor
    }
}

impl Drop for FrontWatch {
    fn drop(&mut self) {
        FOLLOWED.with_borrow_mut(|followed| followed.retain(|f| f.hook != self.hook));
        // SAFETY: the hook was set by this thread and is removed once.
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

unsafe extern "system" fn on_move(
    hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Carets and scroll bars move too.
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    let target = FOLLOWED.with_borrow_mut(|followed| {
        let followed = followed
            .iter_mut()
            .find(|f| f.hook == hook && f.front == hwnd)?;
        followed.place = place_of(hwnd).or(followed.place);
        let now = reaches(bounds_of(hwnd)?, followed.monitor);
        (std::mem::replace(&mut followed.reaches, now) != now).then_some(followed.target)
    });
    if let Some(target) = target {
        // SAFETY: `target` is a window of this thread that outlives its watch.
        let _ = unsafe { PostMessageW(Some(target), WM_FRONT_RESIZED, WPARAM(0), LPARAM(0)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: RectPx = RectPx {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    fn window(left: i32, top: i32, right: i32, bottom: i32) -> Shown {
        Shown {
            bounds: RectPx {
                left,
                top,
                right,
                bottom,
            },
            front: false,
            topmost: false,
            maximized: false,
            listed: true,
        }
    }

    fn game() -> Shown {
        window(0, 0, 1920, 1080)
    }

    fn front(window: Shown) -> Shown {
        Shown {
            front: true,
            ..window
        }
    }

    #[test]
    fn a_game_covers_its_monitor_whatever_explorer_said() {
        for told in [false, true] {
            assert!(is_covered(MONITOR, &[front(game())], told));
        }
        // Some are a pixel larger, or span all monitors.
        assert!(is_covered(
            MONITOR,
            &[front(window(-1920, -1, 3840, 1081))],
            false
        ));
    }

    #[test]
    fn windows_that_leave_room_do_not() {
        let notes = front(window(100, 100, 900, 700));
        assert!(!is_covered(MONITOR, &[], true));
        assert!(!is_covered(MONITOR, &[notes], true));
        assert!(!is_covered(
            MONITOR,
            &[front(window(0, 0, 1920, 1079))],
            true
        ));
    }

    #[test]
    fn a_maximized_window_is_no_game() {
        let maximized = Shown {
            maximized: true,
            ..front(window(-8, -8, 1928, 1088))
        };
        assert!(!is_covered(MONITOR, &[maximized], false));
        assert!(is_covered(MONITOR, &[maximized], true));
    }

    #[test]
    fn turning_to_another_window_over_a_game_ends_it() {
        let notes = window(100, 100, 900, 700);
        assert!(!is_covered(MONITOR, &[front(notes), game()], true));
        assert!(!is_covered(MONITOR, &[notes, game()], true));
        assert!(is_covered(MONITOR, &[front(game()), notes], false));
    }

    #[test]
    fn the_controls_of_a_film_do_not_end_it() {
        let controls = Shown {
            listed: false,
            topmost: true,
            ..front(window(500, 980, 1400, 1060))
        };
        for told in [false, true] {
            assert!(is_covered(MONITOR, &[controls, game()], told));
        }
        let unlisted = Shown {
            listed: false,
            ..front(game())
        };
        assert!(is_covered(MONITOR, &[unlisted], true));
        assert!(!is_covered(MONITOR, &[unlisted], false));
    }

    #[test]
    fn a_player_floating_over_a_game_does_not_end_it() {
        let player = Shown {
            topmost: true,
            ..window(1500, 700, 1900, 900)
        };
        assert!(is_covered(MONITOR, &[player, front(game())], false));
        assert!(is_covered(MONITOR, &[player, game()], false));
        assert!(!is_covered(MONITOR, &[front(player), game()], false));
    }

    #[test]
    fn the_other_monitor_counts_for_itself() {
        let chat = front(window(2000, 100, 3000, 900));
        assert!(is_covered(MONITOR, &[chat, game()], false));
        let film = front(window(1920, 0, 3840, 1080));
        assert!(!is_covered(
            MONITOR,
            &[film, window(100, 100, 900, 700)],
            true
        ));
    }
}
