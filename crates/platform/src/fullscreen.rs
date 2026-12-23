//! Whether a program fills a monitor: a game, a film, a presentation (ADR 0012).

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetForegroundWindow,
    GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed, WS_CAPTION, WS_EX_TOPMOST,
};

use crate::apps::{collect, is_desktop, is_own, shows_on_taskbar};
use crate::geometry::RectPx;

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
            // Some players and games keep off the taskbar; Explorer still knows them.
            let unlisted = told && hwnd == front && !is_desktop(hwnd);
            // SAFETY: a plain query on a window handle.
            let minimized = unsafe { IsIconic(hwnd) }.as_bool();
            !minimized && !is_own(hwnd) && (unlisted || shows_on_taskbar(hwnd))
        })
        .filter_map(|hwnd| shown(hwnd, hwnd == front || hwnd == owner))
        .collect();
    is_covered(monitor, &windows, told)
}

fn shown(hwnd: HWND, front: bool) -> Option<Shown> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; a window that has gone makes the call fail.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    // SAFETY: plain queries on a window handle.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    // SAFETY: as above.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    // SAFETY: as above.
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    Some(Shown {
        bounds: rect.into(),
        front,
        topmost: ex_style & WS_EX_TOPMOST.0 != 0,
        maximized: zoomed && style & WS_CAPTION.0 == WS_CAPTION.0,
    })
}

/// `windows` are front to back.
fn is_covered(monitor: RectPx, windows: &[Shown], told: bool) -> bool {
    let fills = |window: &Shown| {
        let bounds = window.bounds;
        bounds.left <= monitor.left
            && bounds.top <= monitor.top
            && bounds.right >= monitor.right
            && bounds.bottom >= monitor.bottom
            && (!window.maximized || told)
    };
    let mut here = windows
        .iter()
        .filter(|window| fills(window) || monitor.contains(window.bounds.center()));
    // Where the user is decides. When that is another monitor or a panel of Windows, the
    // frontmost window does; what floats over a game does not end it.
    if let Some(front) = here.clone().find(|window| window.front) {
        return fills(front);
    }
    here.find(|window| fills(window) || !window.topmost)
        .is_some_and(fills)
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
