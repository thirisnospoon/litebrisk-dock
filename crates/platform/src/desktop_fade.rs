//! Turns one wallpaper into the next slowly. Windows changes them in one step.
//!
//! The old picture is copied into a window of its own, which lies over the wallpaper and beneath
//! the icons and goes transparent once the new one is there. Explorer's windows are not
//! documented: where they are not as expected, the picture changes in one step, as without this.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, ERROR_TIMEOUT, HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY, ValidateRect};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, FindWindowExW, FindWindowW, GetWindowRect, LWA_ALPHA,
    PW_RENDERFULLCONTENT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetWindowPos, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TRANSPARENT,
};
use windows::core::w;

use crate::error::Context;
use crate::event_loop;
use crate::screen::Canvas;
use crate::{Error, Result};

const COVER: &str = "cover the wallpaper";
/// Explorer needs a moment to read and scale the new picture. The old one is seen meanwhile, so
/// a longer wait costs nothing.
const HOLD: Duration = Duration::from_millis(1500);
const STEP: Duration = Duration::from_millis(15);
/// The wallpaper does not wait longer for its cover.
const READY: Duration = Duration::from_secs(1);
/// Nobody holds a cover for longer.
const LONGEST: Duration = Duration::from_secs(10);

/// The old wallpaper over the new one. It fades once this is dropped, by itself.
#[derive(Debug)]
pub struct Cover {
    _held: Sender<()>,
}

impl Cover {
    /// Covers the wallpaper with a copy of itself, to change it beneath.
    pub fn over_wallpaper(fade: Duration) -> Result<Self> {
        let (held, released) = mpsc::channel();
        let (tell, ready) = mpsc::sync_channel(1);
        // Of its own: while the window lives, its thread shares its input with Explorer's.
        thread::Builder::new()
            .name("wallpaper fade".into())
            .spawn(move || {
                let old = match OldPicture::put_up() {
                    Ok(old) => old,
                    // Nobody listens once it took too long.
                    Err(error) => return drop(tell.send(Err(error))),
                };
                if tell.send(Ok(())).is_ok() {
                    old.wait(&released);
                    old.fade(fade);
                }
            })
            .map_err(|_| late())?;
        ready.recv_timeout(READY).map_err(|_| late())??;
        Ok(Self { _held: held })
    }
}

fn late() -> Error {
    Error::from_code(COVER, ERROR_TIMEOUT.to_hresult())
}

/// The window with the old picture. Used on the thread that made it.
struct OldPicture(HWND);

impl OldPicture {
    fn put_up() -> Result<Self> {
        // SAFETY: a plain search, here and below; the names are constants.
        let desktop = unsafe { FindWindowW(w!("Progman"), None) }.context(COVER)?;
        // SAFETY: as above.
        let icons = unsafe { FindWindowExW(Some(desktop), None, w!("SHELLDLL_DefView"), None) }
            .context(COVER)?;
        // SAFETY: as above.
        let wallpaper =
            unsafe { FindWindowExW(Some(desktop), None, w!("WorkerW"), None) }.context(COVER)?;
        let (outer, bounds) = (bounds(desktop)?, bounds(wallpaper)?);
        let size = SIZE {
            cx: bounds.right - bounds.left,
            cy: bounds.bottom - bounds.top,
        };
        let canvas = picture_of(wallpaper, size)?;
        // SAFETY: a class of Windows' own, which lets the mouse through; no pointers are passed.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                w!("Static"),
                None,
                WS_CHILD,
                bounds.left - outer.left,
                bounds.top - outer.top,
                size.cx,
                size.cy,
                Some(desktop),
                None,
                None,
                None,
            )
        }
        .context(COVER)?;
        let old = Self(window);
        // Unseen until it has its picture.
        old.show_through(0)?;
        // SAFETY: a plain call on live windows: right beneath the icons.
        unsafe {
            SetWindowPos(
                window,
                Some(icons),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .context(COVER)?;
        old.draw(&canvas, size)?;
        old.show_through(u8::MAX)?;
        Ok(old)
    }

    /// Windows keeps what is drawn, so once is enough.
    fn draw(&self, canvas: &Canvas, size: SIZE) -> Result<()> {
        // SAFETY: the window is live; its DC is given back below.
        let dc = unsafe { GetDC(Some(self.0)) };
        // SAFETY: a plain copy between live DCs.
        let drawn = unsafe { BitBlt(dc, 0, 0, size.cx, size.cy, Some(canvas.dc()), 0, 0, SRCCOPY) };
        // SAFETY: got above and given back once.
        unsafe { ReleaseDC(Some(self.0), dc) };
        // Or its class paints over the picture.
        // SAFETY: a plain call on a live window.
        let _ = unsafe { ValidateRect(Some(self.0), None) };
        drawn.context(COVER)
    }

    /// The desktop shows a child window with one opacity for all of it. With a picture from
    /// `UpdateLayeredWindow` it takes the window and shows nothing.
    fn show_through(&self, opacity: u8) -> Result<()> {
        // SAFETY: a plain call on a window of this thread.
        unsafe { SetLayeredWindowAttributes(self.0, COLORREF(0), opacity, LWA_ALPHA) }
            .context(COVER)
    }

    /// Until the new picture is there.
    fn wait(&self, released: &Receiver<()>) {
        let since = Instant::now();
        while since.elapsed() < LONGEST
            && released.recv_timeout(STEP) == Err(RecvTimeoutError::Timeout)
        {
            event_loop::pump();
        }
        let since = Instant::now();
        while since.elapsed() < HOLD {
            event_loop::pump();
            thread::sleep(STEP);
        }
    }

    fn fade(&self, over: Duration) {
        let since = Instant::now();
        loop {
            let opacity = opacity(since.elapsed(), over);
            if opacity == 0 {
                return;
            }
            // Explorer has gone and taken the window along.
            if self.show_through(opacity).is_err() {
                return;
            }
            event_loop::pump();
            thread::sleep(STEP);
        }
    }
}

impl Drop for OldPicture {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread; one that has gone is refused.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// What a window shows, whether or not something covers it.
fn picture_of(window: HWND, size: SIZE) -> Result<Canvas> {
    let canvas = Canvas::create(size.cx, size.cy)?;
    // SAFETY: a live DC with a bitmap of `size`.
    unsafe {
        PrintWindow(
            window,
            canvas.dc(),
            PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT),
        )
    }
    .ok()
    .context(COVER)?;
    Ok(canvas)
}

fn bounds(window: HWND) -> Result<RECT> {
    let mut bounds = RECT::default();
    // SAFETY: `bounds` outlives the call.
    unsafe { GetWindowRect(window, &mut bounds) }.context(COVER)?;
    Ok(bounds)
}

/// How much of the old picture is left, slow at both ends.
fn opacity(elapsed: Duration, over: Duration) -> u8 {
    if elapsed >= over {
        return 0;
    }
    let t = elapsed.as_secs_f32() / over.as_secs_f32();
    let gone = t * t * (3.0 - 2.0 * t);
    ((1.0 - gone) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_picture_goes_evenly_and_entirely() {
        let over = Duration::from_secs(4);
        let steps: Vec<u8> = (0..=400)
            .map(|step| opacity(Duration::from_millis(step * 10), over))
            .collect();
        assert_eq!(steps[0], 255);
        assert_eq!(steps[400], 0);
        assert!(
            steps
                .windows(2)
                .all(|two| two[0] >= two[1] && two[0] - two[1] <= 2)
        );
        assert_eq!(opacity(Duration::ZERO, Duration::ZERO), 0);
    }

    /// Windows takes a window that it then does not show, so what the desktop shows is looked at.
    /// Needs the manifest of the dock next to the test, without which there are no such windows.
    #[test]
    #[ignore = "dims the desktop of this PC for a moment"]
    fn the_cover_is_seen() {
        // SAFETY: a plain search with a constant name.
        let desktop = unsafe { FindWindowW(w!("Progman"), None) }.unwrap();
        let size = SIZE { cx: 640, cy: 400 };
        let light = || -> u64 {
            thread::sleep(Duration::from_millis(100));
            let pixels = picture_of(desktop, size).unwrap().pixels();
            pixels.iter().map(|&part| u64::from(part)).sum()
        };
        let before = light();
        let old = OldPicture::put_up().unwrap();
        let covered = light();
        old.draw(&Canvas::create(size.cx, size.cy).unwrap(), size)
            .unwrap();
        old.show_through(100).unwrap();
        let dimmed = light();
        drop(old);
        assert!(covered.abs_diff(before) < before / 50, "{before} {covered}");
        assert!(dimmed < before * 4 / 5, "{before} {dimmed}");
    }
}
