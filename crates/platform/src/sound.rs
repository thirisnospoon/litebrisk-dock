//! The volume of the default output device, through Core Audio (ADR 0009).
//!
//! The calls ask the audio service: make them from a worker thread that has entered an
//! [`Apartment`](crate::shell::Apartment). Core Audio's callbacks come on threads of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionStateActive, AudioSessionStateExpired,
    DEVICE_STATE, EDataFlow, ERole, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume,
    MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, PCWSTR, implement};

use crate::Result;
use crate::apps::Process;
use crate::error::Context;
use crate::signal::Signal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    /// 0 to 100, as Windows shows it.
    pub percent: u8,
    pub muted: bool,
}

/// What makes sound on a device: a program, whatever number of streams it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// By the path of its executable.
    Program(String),
    /// Windows' own notification sounds.
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceVolume {
    pub source: Source,
    /// Within the device's volume.
    pub volume: Volume,
    /// Making sound now, not only ready to.
    pub active: bool,
}

/// One stream of a source and the volume Windows keeps for it.
struct Session {
    source: Source,
    active: bool,
    volume: ISimpleAudioVolume,
}

/// Far past any real number of streams; more are ignored.
const MAX_SESSIONS: i32 = 256;

/// The default output device, followed as the user changes it. Raises its signal when the
/// volume or the device changed; [`read`](Self::read) then says what it is.
#[derive(Debug)]
pub struct Sound {
    devices: IMMDeviceEnumerator,
    device_watch: IMMNotificationClient,
    /// Set when another device may be the default one.
    stale: Arc<AtomicBool>,
    output: Option<Output>,
    signal: Signal,
}

/// A device's volume and the callback registered with it.
#[derive(Debug)]
struct Output {
    sessions: IAudioSessionManager2,
    volume: IAudioEndpointVolume,
    watch: IAudioEndpointVolumeCallback,
}

impl Sound {
    pub fn new(signal: Signal) -> Result<Self> {
        // SAFETY: plain in-process activation; the caller entered an apartment.
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
                .context("list the sound devices")?;
        let stale = Arc::new(AtomicBool::new(true));
        let device_watch: IMMNotificationClient = DeviceWatch {
            stale: Arc::clone(&stale),
            signal: signal.clone(),
        }
        .into();
        // SAFETY: the client lives in the returned value, which unregisters it on drop.
        unsafe { devices.RegisterEndpointNotificationCallback(&device_watch) }
            .context("watch the sound devices")?;
        Ok(Self {
            devices,
            device_watch,
            stale,
            output: None,
            signal,
        })
    }

    /// The volume now; `None` without an output device.
    pub fn read(&mut self) -> Option<Volume> {
        self.follow();
        let volume = &self.output.as_ref()?.volume;
        // SAFETY: a query on a live interface.
        let level = unsafe { volume.GetMasterVolumeLevelScalar() };
        // SAFETY: as above.
        let muted = unsafe { volume.GetMute() };
        match (level, muted) {
            (Ok(level), Ok(muted)) => Some(Volume {
                percent: percent(level),
                muted: muted.as_bool(),
            }),
            // The device went away, or the audio service did.
            _ => {
                self.stale.store(true, Ordering::Release);
                None
            }
        }
    }

    /// Changes the volume by `by` of the whole range. Louder also turns the sound back on.
    pub fn change(&mut self, by: f32) -> Result<()> {
        const CHANGE: &str = "change the volume";
        self.follow();
        let Some(output) = &self.output else {
            return Ok(());
        };
        // SAFETY: a query on a live interface.
        let level = unsafe { output.volume.GetMasterVolumeLevelScalar() }.context(CHANGE)?;
        let level = (level + by).clamp(0.0, 1.0);
        // SAFETY: a level in range; no event context.
        unsafe {
            output
                .volume
                .SetMasterVolumeLevelScalar(level, std::ptr::null())
        }
        .context(CHANGE)?;
        if by > 0.0 {
            // SAFETY: no event context.
            unsafe { output.volume.SetMute(false, std::ptr::null()) }.context(CHANGE)?;
        }
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<()> {
        self.follow();
        let Some(output) = &self.output else {
            return Ok(());
        };
        // SAFETY: a call on a live interface; no event context.
        unsafe { output.volume.SetMute(muted, std::ptr::null()) }.context("mute the sound")
    }

    /// Sets the volume to `level`, from 0 to 1. Any but none also turns the sound back on.
    pub fn set(&mut self, level: f32) -> Result<()> {
        const SET: &str = "set the volume";
        self.follow();
        let Some(output) = &self.output else {
            return Ok(());
        };
        let level = level.clamp(0.0, 1.0);
        // SAFETY: a level in range; no event context.
        unsafe {
            output
                .volume
                .SetMasterVolumeLevelScalar(level, std::ptr::null())
        }
        .context(SET)?;
        if level > 0.0 {
            // SAFETY: no event context.
            unsafe { output.volume.SetMute(false, std::ptr::null()) }.context(SET)?;
        }
        Ok(())
    }

    /// The volume of each source on the device, those making sound first. A source with
    /// several streams has the volume of its loudest.
    pub fn sources(&mut self) -> Result<Vec<SourceVolume>> {
        let mut sources: Vec<SourceVolume> = Vec::new();
        for session in self.sessions()? {
            // SAFETY: a query on a live interface.
            let level = unsafe { session.volume.GetMasterVolume() };
            // SAFETY: as above.
            let muted = unsafe { session.volume.GetMute() };
            // The stream may have ended since it was listed.
            let (Ok(level), Ok(muted)) = (level, muted) else {
                continue;
            };
            let volume = Volume {
                percent: percent(level),
                muted: muted.as_bool(),
            };
            match sources.iter_mut().find(|s| s.source == session.source) {
                Some(known) => {
                    known.active |= session.active;
                    known.volume.percent = known.volume.percent.max(volume.percent);
                    known.volume.muted &= volume.muted;
                }
                None => sources.push(SourceVolume {
                    source: session.source,
                    volume,
                    active: session.active,
                }),
            }
        }
        sources.sort_by_key(|source| (source.source == Source::System, !source.active));
        Ok(sources)
    }

    /// Sets the volume of every stream of a source, as [`set`](Self::set) does the device's.
    pub fn set_source(&mut self, source: &Source, level: f32) -> Result<()> {
        const SET: &str = "set a program's volume";
        let level = level.clamp(0.0, 1.0);
        for session in self.sessions()? {
            if session.source != *source {
                continue;
            }
            // SAFETY: a level in range; no event context.
            unsafe { session.volume.SetMasterVolume(level, std::ptr::null()) }.context(SET)?;
            if level > 0.0 {
                // SAFETY: no event context.
                unsafe { session.volume.SetMute(false, std::ptr::null()) }.context(SET)?;
            }
        }
        Ok(())
    }

    /// Changes the volume of the program at `exe` by a part of its range, and returns what it is
    /// then; `None` when the program has no sound now. Its streams get the volume of the
    /// loudest.
    pub fn turn_program(&mut self, exe: &str, by: f32) -> Result<Option<Volume>> {
        let mut sessions = self.sessions()?;
        sessions.retain(|session| {
            matches!(&session.source, Source::Program(path) if path.to_lowercase() == exe.to_lowercase())
        });
        let mut loudest: Option<f32> = None;
        for session in &sessions {
            // SAFETY: a query on a live interface; a stream that has ended fails.
            if let Ok(level) = unsafe { session.volume.GetMasterVolume() } {
                loudest = Some(loudest.map_or(level, |known| known.max(level)));
            }
        }
        let Some(loudest) = loudest else {
            return Ok(None);
        };
        let level = (loudest + by).clamp(0.0, 1.0);
        let source = sessions.swap_remove(0).source;
        self.set_source(&source, level)?;
        Ok(Some(Volume {
            percent: percent(level),
            muted: false,
        }))
    }

    fn sessions(&mut self) -> Result<Vec<Session>> {
        const LIST: &str = "list the programs with sound";
        self.follow();
        let Some(output) = &self.output else {
            return Ok(Vec::new());
        };
        // SAFETY: a query on a live interface.
        let list = unsafe { output.sessions.GetSessionEnumerator() }.context(LIST)?;
        // SAFETY: as above.
        let count = unsafe { list.GetCount() }.context(LIST)?;
        Ok((0..count.min(MAX_SESSIONS))
            .filter_map(|index| {
                // SAFETY: an index below the count.
                let control = unsafe { list.GetSession(index) }.ok()?;
                session(&control.cast().ok()?)
            })
            .collect())
    }

    /// Turns to the device that is the default one now, if that may have changed.
    fn follow(&mut self) {
        if self.stale.swap(false, Ordering::AcqRel) {
            self.output = None;
            // Without a device there is nothing to open; the watch tells when one comes.
            self.output = self.open().ok();
        }
    }

    fn open(&self) -> Result<Output> {
        const OPEN: &str = "open the sound device";
        // SAFETY: a query on a live interface.
        let device =
            unsafe { self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia) }.context(OPEN)?;
        // SAFETY: the interface asked for is the type of the result; no parameters.
        let volume: IAudioEndpointVolume =
            unsafe { device.Activate(CLSCTX_INPROC_SERVER, None) }.context(OPEN)?;
        let watch: IAudioEndpointVolumeCallback = VolumeWatch {
            signal: self.signal.clone(),
        }
        .into();
        // SAFETY: the callback lives in the returned value, which unregisters it on drop.
        unsafe { volume.RegisterControlChangeNotify(&watch) }.context("watch the volume")?;
        // SAFETY: as above.
        let sessions = unsafe { device.Activate(CLSCTX_INPROC_SERVER, None) }.context(OPEN)?;
        Ok(Output {
            sessions,
            volume,
            watch,
        })
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: the client registered in `new`.
        let _ = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.device_watch)
        };
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: the callback registered in `open`.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.watch) };
    }
}

/// `None` for a stream that has ended, or whose program cannot be told.
fn session(control: &IAudioSessionControl2) -> Option<Session> {
    // SAFETY: a query on a live interface.
    let state = unsafe { control.GetState() }.ok()?;
    if state == AudioSessionStateExpired {
        return None;
    }
    // SAFETY: as above.
    let source = if unsafe { control.IsSystemSoundsSession() } == S_OK {
        Source::System
    } else {
        // SAFETY: as above.
        let pid = unsafe { control.GetProcessId() }.ok()?;
        Source::Program(Process::open(pid)?.image_path()?)
    };
    Some(Session {
        source,
        active: state == AudioSessionStateActive,
        volume: control.cast().ok()?,
    })
}

fn percent(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch {
    signal: Signal,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        self.signal.raise();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch {
    stale: Arc<AtomicBool>,
    signal: Signal,
}

impl DeviceWatch {
    fn changed(&self) {
        self.stale.store(true, Ordering::Release);
        self.signal.raise();
    }
}

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && role == eMultimedia {
            self.changed();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_shown_as_windows_shows_it() {
        assert_eq!(percent(0.0), 0);
        assert_eq!(percent(0.004), 0);
        assert_eq!(percent(0.255), 26);
        assert_eq!(percent(1.0), 100);
        assert_eq!(percent(7.0), 100);
    }

    #[test]
    fn each_source_is_listed_once() {
        let _apartment = crate::shell::Apartment::enter().unwrap();
        // A PC without the audio service or a device has none.
        let Ok(mut sound) = Sound::new(Signal::new(crate::window::Waker::idle())) else {
            return;
        };
        let sources = sound.sources().unwrap_or_default();
        for (at, source) in sources.iter().enumerate() {
            assert!(source.volume.percent <= 100);
            assert!(sources[..at].iter().all(|s| s.source != source.source));
        }
    }
}
