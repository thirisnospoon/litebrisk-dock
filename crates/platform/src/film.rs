//! Films and sounds, played by Media Foundation as part of a visual tree.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine,
    IMFMediaEngineClassFactory, IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
    MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION, MFCreateAttributes, MFCreateDXGIDeviceManager,
    MFSTARTUP_FULL, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, Interface, implement};

use crate::compose::{Compositor, Layer};
use crate::error::Context;
use crate::handle::OwnedHandle;
use crate::signal::Signal;
use crate::{Error, Result};

const PLAY: &str = "play the film";

/// Media Foundation, for as long as something plays.
#[derive(Debug)]
struct Started;

impl Started {
    fn new() -> Result<Self> {
        // SAFETY: balanced by `MFShutdown` in `Drop`.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.context(PLAY)?;
        Ok(Self)
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: balances the start in `new`.
        let _ = unsafe { MFShutdown() };
    }
}

#[derive(Debug, Default)]
struct State {
    ready: AtomicBool,
    failed: AtomicBool,
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    state: Arc<State>,
    signal: Signal,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
        let told = match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => &self.state.ready,
            MF_MEDIA_ENGINE_EVENT_ERROR => &self.state.failed,
            _ => return Ok(()),
        };
        told.store(true, Ordering::Release);
        self.signal.raise();
        Ok(())
    }
}

/// What is known of a film so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Opening,
    /// Its size in pixels; `None` for a sound.
    Ready(Option<(u32, u32)>),
    /// Windows cannot play it.
    Failed,
}

/// A film or a sound that plays from the start. It stops when dropped.
#[derive(Debug)]
pub struct Film {
    engine: IMFMediaEngine,
    state: Arc<State>,
    /// What the engine shows its pictures with.
    _device: ID3D11Device,
    /// Dropped last.
    _started: Started,
}

impl Film {
    /// Opens the file at `path`; `signal` is raised when more is known.
    pub fn open(path: &str, signal: Signal) -> Result<Self> {
        let started = Started::new()?;
        let device = device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))?;
        let shared: ID3D11Multithread = device.cast().context(PLAY)?;
        // The engine draws from its own threads.
        // SAFETY: a plain call on a live device.
        let _ = unsafe { shared.SetMultithreadProtected(true) };
        let (mut token, mut manager) = (0, None::<IMFDXGIDeviceManager>);
        // SAFETY: two valid out pointers.
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager) }.context(PLAY)?;
        let manager = some(manager)?;
        // SAFETY: a live device and the token that came with the manager.
        unsafe { manager.ResetDevice(&device, token) }.context(PLAY)?;
        let state = Arc::new(State::default());
        let notify: IMFMediaEngineNotify = Notify {
            state: Arc::clone(&state),
            signal,
        }
        .into();
        let mut attributes = None::<IMFAttributes>;
        // SAFETY: a valid out pointer.
        unsafe { MFCreateAttributes(&mut attributes, 3) }.context(PLAY)?;
        let attributes = some(attributes)?;
        // SAFETY: known keys with values of their types, here and below; the attributes keep
        // both objects alive.
        unsafe { attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify) }.context(PLAY)?;
        // SAFETY: as above.
        unsafe { attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager) }.context(PLAY)?;
        let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
        // SAFETY: as above.
        unsafe { attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format) }
            .context(PLAY)?;
        // SAFETY: plain in-process activation; the caller entered an apartment.
        let factory: IMFMediaEngineClassFactory = unsafe {
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
        }
        .context(PLAY)?;
        // SAFETY: live attributes with what the engine needs.
        let engine = unsafe { factory.CreateInstance(0, &attributes) }.context(PLAY)?;
        let film = Self {
            engine,
            state,
            _device: device,
            _started: started,
        };
        // SAFETY: plain calls on the live engine, here and below.
        unsafe { film.extended()?.EnableWindowlessSwapchainMode(true) }.context(PLAY)?;
        // SAFETY: as above; the engine copies the name.
        unsafe { film.engine.SetSource(&BSTR::from(path)) }.context(PLAY)?;
        Ok(film)
    }

    #[must_use]
    pub fn progress(&self) -> Progress {
        if self.state.failed.load(Ordering::Acquire) {
            return Progress::Failed;
        }
        if !self.state.ready.load(Ordering::Acquire) {
            return Progress::Opening;
        }
        let (mut width, mut height) = (0, 0);
        // SAFETY: two valid out pointers; a sound has no size and fails.
        let size = unsafe {
            self.engine
                .GetNativeVideoSize(Some(&mut width), Some(&mut height))
        };
        Progress::Ready((size.is_ok() && width > 0 && height > 0).then_some((width, height)))
    }

    /// Its length in seconds, when it has one.
    #[must_use]
    pub fn length(&self) -> Option<f64> {
        // SAFETY: a plain query on the live engine.
        let length = unsafe { self.engine.GetDuration() };
        (length.is_finite() && length > 0.0).then_some(length)
    }

    pub fn play(&self) -> Result<()> {
        // SAFETY: a plain call on the live engine.
        unsafe { self.engine.Play() }.context(PLAY)
    }

    pub fn pause(&self) -> Result<()> {
        // SAFETY: a plain call on the live engine.
        unsafe { self.engine.Pause() }.context(PLAY)
    }

    /// A layer that shows the pictures, `size` pixels large.
    pub fn layer(&self, compositor: &Compositor, size: (u32, u32)) -> Result<Layer> {
        let engine = self.extended()?;
        let place = RECT {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        };
        // SAFETY: the rectangle outlives the call.
        unsafe { engine.UpdateVideoStream(None, Some(&place), None) }.context(PLAY)?;
        // SAFETY: a plain call on the live engine.
        let handle = unsafe { engine.GetVideoSwapchainHandle() }.context(PLAY)?;
        if handle.is_invalid() {
            return Err(Error::from_code(PLAY, windows::Win32::Foundation::E_HANDLE));
        }
        // SAFETY: the handle is the caller's to close.
        let handle = unsafe { OwnedHandle::new(handle) };
        compositor.layer_of_surface(handle.raw())
    }

    fn extended(&self) -> Result<IMFMediaEngineEx> {
        self.engine.cast().context(PLAY)
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        // SAFETY: the engine is not used after this.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

fn some<T>(made: Option<T>) -> Result<T> {
    made.ok_or_else(|| Error::from_code(PLAY, windows::Win32::Foundation::E_POINTER))
}

fn device(driver: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: a valid out pointer; no adapter and no list of feature levels take the defaults.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .context(PLAY)?;
    some(device)
}
