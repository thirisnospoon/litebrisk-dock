# 0001. Win32, DirectComposition and Direct2D, no UI framework

Accepted, 2026-12-20.

## Decision

The dock is a plain Win32 window whose content is a DirectComposition visual tree. Bitmaps
for the visuals are drawn once with Direct2D (and DirectWrite for text) into composition
surfaces; motion is done by changing visual transforms and committing, so the compositor
moves pixels the app drew once. Everything goes through the `windows` crate. There is no
UI framework.

The window is `WS_POPUP` with `WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE |
WS_EX_NOREDIRECTIONBITMAP`: no taskbar button, not in Alt+Tab, never takes focus, and no
redirection surface, so the visuals are the only content.

## Why

A dock is a row of icons that grow under the pointer. Per frame it changes a few dozen
numbers. A framework that lays out and paints a widget tree does far more than that, and the
parts a dock needs most (topmost tool windows, an appbar, click-through, a backdrop under a
shape that changes) are the parts frameworks hide.

With composition, a frame while the pointer moves is: compute the layout (pure arithmetic in
`domain`), set transforms, commit. No pixels are drawn on the CPU or GPU by the app during
motion. Between frames nothing runs.

## Frame pacing

While something animates, the UI thread drains its messages, computes one frame, commits,
and waits on `DCompositionWaitForCompositorClock`, which returns at the compositor's next
tick (the display's refresh). When nothing animates the thread blocks in `GetMessageW`.
Pointer moves do not draw directly; they mark the scene dirty, and the next tick draws once,
so a 1000 Hz mouse costs one frame per refresh.

## Rejected

- GPUI (what Litebrisk Battery uses): 8 MB and about 20 MB idle for features a dock does not
  use, a patch to stop it waking on every refresh, and no access to the window styles and
  composition the dock needs.
- WinUI 3, WPF: a runtime of tens of megabytes, a garbage collector, and the same distance
  from the window.
- WebView2 (Tauri and the like): several processes and well over 100 MB.
- Drawing every frame with Direct2D into a swap chain: correct, but redraws pixels that do
  not change; composition moves them for free.
- `UpdateLayeredWindow`: CPU blending of the whole window on every change.

## Consequences

- Windows 11 only: `DCompositionWaitForCompositorClock` exists from Windows 11. On Windows 10
  the import fails at load, before any code runs; the README says so.
- The app owns a GPU device and must rebuild the scene when the device is lost. That path is
  part of the design: the scene is rebuilt from the model when a commit or draw reports it.
- Accessibility: the dock exposes nothing to screen readers in the first slices. UI
  Automation for the item row is planned before 1.0.
