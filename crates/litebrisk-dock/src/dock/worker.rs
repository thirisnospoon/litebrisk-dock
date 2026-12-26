//! The shell thread: the calls that may block (icons, launching, reading other programs'
//! windows) run here, never on the UI thread. Results come back through a channel and a
//! wake-up posted to the window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use domain::apps::AppKey;
use domain::launchpad::Order;
use domain::load::{Share, Used, busiest, largest, shares};
use platform::apps::{self, WindowId};
use platform::autostart;
use platform::brightness;
use platform::drop_files;
use platform::jump_list::{self, JumpList, Link};
use platform::load::{self, Counters, Load};
use platform::network::{self, Network, NetworkWatch};
use platform::power::{self, PowerMode};
use platform::recent_files::{self, OpenedBy};
use platform::session::{self, End};
use platform::shell::{self, Apartment, Pixels};
use platform::signal::Signal;
use platform::sound::{Sound, Source, SourceVolume, Volume};
use platform::tray::{IconImage, IconKey};
use platform::window::Waker;
use store::Settings;
use store::cache::Cache;

use super::menu::Channel;
use crate::product::AUTOSTART_TASK;

/// The most apps whose shell names are remembered between listings.
const MAX_NAMES: usize = 256;
/// The most recent files a menu shows.
const MOST_RECENT: usize = 6;
/// The most programs shown as keeping the PC busy, of each kind.
const MOST_BUSY: usize = 4;
/// The edge of their icons, in pixels: enough at the largest common scale.
const PROGRAM_ICON: u32 = 32;
/// A look at the processes older than this says little about what is busy now.
const LOOK_LASTS: Duration = Duration::from_secs(10);

pub(crate) enum Job {
    Icon {
        /// Results for an older generation (an earlier scale) are ignored.
        generation: u64,
        name: String,
        size: u32,
    },
    Launch {
        name: String,
        /// As administrator.
        elevated: bool,
    },
    /// Opens files with an app: a program by its path, or a Store app by its id.
    OpenWith { app: Opener, files: Vec<String> },
    /// Finds what the app of an item offers; `name` is the item's.
    Offers {
        name: String,
        /// Whose recent files.
        by: Option<OpenedBy>,
        key: AppKey,
    },
    /// Does something an app offered.
    RunAction(Link),
    /// Shows a file in its folder.
    Reveal { path: String },
    /// Locks, ends the session or turns the PC off.
    End(End),
    /// What the app of an item is called.
    Title { name: String },
    /// What names the app each pin opens.
    Identify { generation: u64, names: Vec<String> },
    /// The windows the taskbar would show.
    Windows,
    /// Draws a copy of a tray icon at `size` pixels.
    TrayIcon {
        generation: u64,
        key: IconKey,
        image: Arc<IconImage>,
        size: u32,
    },
    /// Writes the settings; jobs run in order, so the last save wins.
    Save { settings: Settings, path: PathBuf },
    /// Writes the programs and icons the launchpad shows first.
    SaveCache { cache: Cache, path: PathBuf },
    /// Writes the launchpad's order, likewise.
    SaveOrder { order: Order, path: PathBuf },
    /// Turns the start at sign-in on or off, or only reads it (`None`).
    Autostart { turn: Option<bool> },
    /// Reads the volume, after changing it when `change` says so. The first one also starts
    /// raising the signal when it changes.
    Sound {
        signal: Signal,
        change: Option<SoundChange>,
    },
    /// Sets a level of the mixer to so many percent. The answer tells that it is done.
    Level {
        signal: Signal,
        channel: Channel,
        percent: u8,
    },
    /// Changes the volume of the program at `exe` by a part of its range; `name` is the item's.
    TurnApp {
        signal: Signal,
        name: String,
        exe: String,
        by: f32,
    },
    /// Reads how busy the PC has been since the last time.
    Load,
    /// Finds the programs that keep the PC busy, or looks at them for the first time only.
    Busy { again: bool },
    /// Reads the volume of each program with sound.
    Mixer { signal: Signal },
    /// Reads the network. The first one also starts raising the signal when it changes.
    Network { signal: Signal },
    /// Reads the power mode of a power source, after setting it to `set`.
    PowerMode {
        plugged_in: bool,
        set: Option<PowerMode>,
    },
}

/// What opens files dropped on an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Opener {
    Program(String),
    StoreApp(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SoundChange {
    /// By this much of the whole range.
    Volume(f32),
    Muted(bool),
}

/// A window the taskbar would show, with what names its app.
#[derive(Debug, Clone)]
pub(crate) struct Running {
    pub(crate) window: WindowId,
    pub(crate) key: AppKey,
    /// On another virtual desktop.
    pub(crate) elsewhere: bool,
    /// The shell name that shows the app's icon and pins it; `None` when it has none.
    pub(crate) name: Option<String>,
}

/// The programs that keep the PC busy, by their names.
#[derive(Debug)]
pub(crate) enum Busy {
    /// There was nothing to compare with; ask again after `load::APART`.
    Wait,
    Programs {
        busiest: Vec<Share<Program>>,
        largest: Vec<Share<Program>>,
    },
}

/// A running program as the user knows it.
#[derive(Debug)]
pub(crate) struct Program {
    pub(crate) name: String,
    pub(crate) icon: Option<Arc<Pixels>>,
}

pub(crate) enum Done {
    Offers {
        name: String,
        recent: platform::Result<Vec<PathBuf>>,
        list: platform::Result<JumpList>,
    },
    Icon {
        generation: u64,
        name: String,
        result: platform::Result<Pixels>,
    },
    Launch {
        result: platform::Result<()>,
    },
    Title {
        name: String,
        result: platform::Result<String>,
    },
    Identify {
        generation: u64,
        keys: Vec<AppKey>,
    },
    Windows(Vec<Running>),
    Save {
        result: store::Result<()>,
    },
    /// Whether the dock starts at sign-in now.
    Autostart {
        turn: Option<bool>,
        result: platform::Result<bool>,
    },
    /// The volume; `None` without an output device.
    Sound(platform::Result<Option<Volume>>),
    Level(platform::Result<()>),
    /// `None` the first time.
    Load(platform::Result<Option<Load>>),
    Busy(platform::Result<Busy>),
    /// The volume of an item's program; `None` when it has no sound now.
    TurnApp {
        name: String,
        result: platform::Result<Option<Volume>>,
    },
    /// Each with its name.
    Mixer(platform::Result<Vec<(String, SourceVolume)>>),
    /// The network; `None` when the PC is on none.
    Network(platform::Result<Option<Network>>),
    PowerMode {
        plugged_in: bool,
        set: Option<PowerMode>,
        /// `None` when the active power plan has no modes.
        result: platform::Result<Option<PowerMode>>,
        /// Of the PC's own screen, in percent.
        brightness: Option<u8>,
    },
    TrayIcon {
        generation: u64,
        key: IconKey,
        /// The copy that was drawn; a newer copy of the same icon makes this result stale.
        image: Arc<IconImage>,
        result: platform::Result<Pixels>,
    },
}

#[derive(Debug)]
pub(crate) struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

impl Worker {
    /// Starts the thread. It ends when the `Worker` is dropped and its current call returns;
    /// it is not joined, because a shell call can block for as long as a network share takes
    /// to answer and the UI must not wait for it.
    pub(crate) fn spawn(waker: Waker) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel::<Done>();
        thread::Builder::new().name("shell".into()).spawn(move || {
            let apartment = Apartment::enter();
            let mut kept = Kept::default();
            for job in inbox {
                let result = match &apartment {
                    Ok(_) => run(job, &mut kept),
                    Err(error) => fail(job, error),
                };
                if outbox.send(result).is_err() || !waker.wake() {
                    break;
                }
            }
        })?;
        Ok(Self { jobs, done })
    }

    /// Queues `job`. A worker that has stopped drops it; the caller sees no result, which is
    /// what an icon that never loads looks like.
    pub(crate) fn submit(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Lets another thread queue jobs.
    pub(crate) fn sender(&self) -> Sender<Job> {
        self.jobs.clone()
    }

    /// The next finished job, without waiting.
    pub(crate) fn next(&self) -> Option<Done> {
        // Empty and disconnected both mean nothing more to handle now.
        self.done.try_recv().ok()
    }

    /// The next finished job, waiting for it at most `limit`.
    pub(crate) fn next_within(&self, limit: Duration) -> Option<Done> {
        self.done.recv_timeout(limit).ok()
    }
}

fn run(job: Job, kept: &mut Kept) -> Done {
    match job {
        Job::Icon {
            generation,
            name,
            size,
        } => Done::Icon {
            generation,
            result: shell::icon(&name, size),
            name,
        },
        Job::Launch { name, elevated } => Done::Launch {
            result: if elevated {
                shell::launch_elevated(&name)
            } else {
                shell::launch(&name)
            },
        },
        Job::Offers { name, by, key } => Done::Offers {
            recent: by.map_or(Ok(Vec::new()), |by| recent_files::find(&by, MOST_RECENT)),
            list: kept.jump_list(&key),
            name,
        },
        Job::RunAction(link) => Done::Launch {
            result: jump_list::run(&link),
        },
        Job::OpenWith { app, files } => Done::Launch {
            result: match app {
                Opener::Program(exe) => drop_files::open_with_program(&exe, &files),
                Opener::StoreApp(id) => drop_files::open_with_app(&id, &files),
            },
        },
        Job::Reveal { path } => Done::Launch {
            result: shell::reveal(&path),
        },
        Job::End(how) => Done::Launch {
            result: session::end(how),
        },
        Job::Title { name } => Done::Title {
            result: shell::title(&name),
            name,
        },
        Job::Identify { generation, names } => Done::Identify {
            generation,
            keys: names
                .iter()
                .map(|name| match shell::identity(name) {
                    Ok(identity) => {
                        AppKey::new(identity.app_id.as_deref(), identity.exe.as_deref())
                    }
                    Err(_) => AppKey::default(),
                })
                .collect(),
        },
        Job::Save { settings, path } => Done::Save {
            result: settings.save(&path),
        },
        Job::SaveOrder { order, path } => save_order(&order, &path),
        Job::SaveCache { cache, path } => Done::Save {
            result: cache.save(&path),
        },
        Job::TrayIcon {
            generation,
            key,
            image,
            size,
        } => tray_icon(generation, key, image, size),
        Job::Autostart { turn } => Done::Autostart {
            turn,
            result: start_at_sign_in(turn),
        },
        Job::Sound { signal, change } => Done::Sound(kept.sound(signal, change)),
        Job::Level {
            signal,
            channel,
            percent,
        } => Done::Level(kept.set_level(signal, &channel, percent)),
        Job::TurnApp {
            signal,
            name,
            exe,
            by,
        } => Done::TurnApp {
            name,
            result: kept
                .output(signal)
                .and_then(|sound| sound.turn_program(&exe, by)),
        },
        Job::Load => Done::Load(kept.load()),
        Job::Busy { again } => Done::Busy(kept.busy(again)),
        Job::Mixer { signal } => Done::Mixer(kept.mixer(signal)),
        Job::Network { signal } => Done::Network(kept.network(signal)),
        Job::PowerMode { plugged_in, set } => Done::PowerMode {
            plugged_in,
            set,
            result: set
                .map_or(Ok(()), |mode| power::set_mode(plugged_in, mode))
                .and_then(|()| power::mode(plugged_in)),
            brightness: brightness::read(),
        },
        Job::Windows => Done::Windows(
            apps::app_windows()
                .into_iter()
                .map(|window| {
                    let key = AppKey::new(window.app_id.as_deref(), window.exe.as_deref());
                    Running {
                        window: window.id,
                        elsewhere: window.elsewhere,
                        name: kept.names.get(&key, &window),
                        key,
                    }
                })
                .collect(),
        ),
    }
}

/// Whether the dock starts at sign-in, after changing it when `turn` says so.
fn start_at_sign_in(turn: Option<bool>) -> platform::Result<bool> {
    let exe = platform::process::this_executable()?;
    match turn {
        Some(true) => autostart::turn_on(AUTOSTART_TASK, &exe)?,
        Some(false) => autostart::turn_off(AUTOSTART_TASK)?,
        None => {}
    }
    autostart::is_on(AUTOSTART_TASK, &exe)
}

/// Without COM nothing on this thread works; every job reports that.
fn fail(job: Job, error: &platform::Error) -> Done {
    match job {
        Job::Icon {
            generation, name, ..
        } => Done::Icon {
            generation,
            name,
            result: Err(error.clone()),
        },
        Job::Launch { .. } | Job::OpenWith { .. } | Job::RunAction(_) | Job::Reveal { .. } => {
            Done::Launch {
                result: Err(error.clone()),
            }
        }
        Job::Offers { name, .. } => Done::Offers {
            name,
            recent: Err(error.clone()),
            list: Err(error.clone()),
        },
        Job::Title { name } => Done::Title {
            name,
            result: Err(error.clone()),
        },
        Job::Identify { generation, names } => Done::Identify {
            generation,
            keys: vec![AppKey::default(); names.len()],
        },
        Job::Windows => Done::Windows(Vec::new()),
        Job::Sound { .. } => Done::Sound(Err(error.clone())),
        Job::Level { .. } => Done::Level(Err(error.clone())),
        Job::TurnApp { name, .. } => Done::TurnApp {
            name,
            result: Err(error.clone()),
        },
        Job::Load => Done::Load(Err(error.clone())),
        Job::Busy { .. } => Done::Busy(Err(error.clone())),
        Job::Mixer { .. } => Done::Mixer(Err(error.clone())),
        Job::Network { .. } => Done::Network(Err(error.clone())),
        Job::PowerMode { plugged_in, set } => Done::PowerMode {
            plugged_in,
            set,
            result: Err(error.clone()),
            brightness: None,
        },
        Job::Autostart { turn } => Done::Autostart {
            turn,
            result: Err(error.clone()),
        },
        // Ending the session, saving and drawing tray icons need no COM.
        Job::End(how) => Done::Launch {
            result: session::end(how),
        },
        Job::SaveCache { cache, path } => Done::Save {
            result: cache.save(&path),
        },
        Job::SaveOrder { order, path } => save_order(&order, &path),
        Job::Save { settings, path } => Done::Save {
            result: settings.save(&path),
        },
        Job::TrayIcon {
            generation,
            key,
            image,
            size,
        } => tray_icon(generation, key, image, size),
    }
}

fn save_order(order: &Order, path: &Path) -> Done {
    Done::Save {
        result: store::launchpad::save(order, path),
    }
}

fn tray_icon(generation: u64, key: IconKey, image: Arc<IconImage>, size: u32) -> Done {
    Done::TrayIcon {
        generation,
        key,
        result: image.pixels(size),
        image,
    }
}

/// What the thread keeps between jobs.
#[derive(Default)]
struct Kept {
    names: Names,
    sound: Option<Sound>,
    /// Names of programs with sound, by path.
    programs: HashMap<String, String>,
    /// Icons of programs that keep the PC busy, by path.
    icons: HashMap<String, Option<Arc<Pixels>>>,
    /// What Windows knows programs without an AppUserModelID as, by path.
    program_ids: HashMap<String, Vec<String>>,
    network: Option<NetworkWatch>,
    counters: Option<Counters>,
    /// What the processes had used at the last look.
    used: Option<(Instant, Vec<Used<String>>)>,
}

impl Kept {
    fn sound(
        &mut self,
        signal: Signal,
        change: Option<SoundChange>,
    ) -> platform::Result<Option<Volume>> {
        let sound = self.output(signal)?;
        match change {
            Some(SoundChange::Volume(by)) => sound.change(by)?,
            Some(SoundChange::Muted(muted)) => sound.set_muted(muted)?,
            None => {}
        }
        Ok(sound.read())
    }

    fn output(&mut self, signal: Signal) -> platform::Result<&mut Sound> {
        Ok(match &mut self.sound {
            Some(sound) => sound,
            none => none.insert(Sound::new(signal)?),
        })
    }

    fn set_level(
        &mut self,
        signal: Signal,
        channel: &Channel,
        percent: u8,
    ) -> platform::Result<()> {
        let level = f32::from(percent) / 100.0;
        match channel {
            Channel::Screen => brightness::set(percent),
            Channel::Device => self.output(signal)?.set(level),
            Channel::Source(source) => self.output(signal)?.set_source(source, level),
        }
    }

    fn mixer(&mut self, signal: Signal) -> platform::Result<Vec<(String, SourceVolume)>> {
        let sources = self.output(signal)?.sources()?;
        Ok(sources
            .into_iter()
            .map(|source| (self.source_name(&source.source), source))
            .collect())
    }

    fn load(&mut self) -> platform::Result<Option<Load>> {
        let now = Counters::read()?;
        let before = self.counters.replace(now);
        before.map(|before| now.since(&before)).transpose()
    }

    fn busy(&mut self, again: bool) -> platform::Result<Busy> {
        let recent = self.used.take_if(|(at, _)| at.elapsed() < LOOK_LASTS);
        let Some((at, before)) = recent.filter(|_| again) else {
            self.used = Some((Instant::now(), load::processes()?));
            return Ok(Busy::Wait);
        };
        let passed = at.elapsed();
        if passed < load::APART {
            self.used = Some((at, before));
            return Ok(Busy::Wait);
        }
        let now = load::processes()?;
        let shares = shares(&before, &now, passed, load::processors());
        let mut named = |list: Vec<Share<String>>| {
            list.into_iter()
                .map(|share| Share {
                    cpu: share.cpu,
                    memory: share.memory,
                    program: Program {
                        icon: self.program_icon(&share.program),
                        name: self.source_name(&Source::Program(share.program)),
                    },
                })
                .collect()
        };
        Ok(Busy::Programs {
            busiest: named(busiest(&shares, MOST_BUSY)),
            largest: named(largest(&shares, MOST_BUSY)),
        })
    }

    fn jump_list(&mut self, key: &AppKey) -> platform::Result<JumpList> {
        if let Some(id) = key.app_id() {
            return jump_list::read(&[id.to_owned()]);
        }
        let Some(exe) = key.exe() else {
            return Ok(JumpList::default());
        };
        if let Some(ids) = self.program_ids.get(exe) {
            return jump_list::read(ids);
        }
        if self.program_ids.len() >= MAX_NAMES {
            self.program_ids.clear();
        }
        let ids = shell::program_ids(exe)?;
        jump_list::read(self.program_ids.entry(exe.to_owned()).or_insert(ids))
    }

    fn program_icon(&mut self, path: &str) -> Option<Arc<Pixels>> {
        if let Some(icon) = self.icons.get(path) {
            return icon.clone();
        }
        if self.icons.len() >= MAX_NAMES {
            self.icons.clear();
        }
        let icon = shell::icon(path, PROGRAM_ICON).ok().map(Arc::new);
        self.icons.insert(path.to_owned(), icon.clone());
        icon
    }

    fn source_name(&mut self, source: &Source) -> String {
        let path = match source {
            Source::System => return "System sounds".into(),
            Source::Program(path) => path,
        };
        if let Some(name) = self.programs.get(path) {
            return name.clone();
        }
        if self.programs.len() >= MAX_NAMES {
            self.programs.clear();
        }
        let name = shell::title(path).unwrap_or_else(|_| {
            let file = Path::new(path).file_stem().unwrap_or_default();
            file.to_string_lossy().into_owned()
        });
        self.programs.insert(path.clone(), name.clone());
        name
    }

    fn network(&mut self, signal: Signal) -> platform::Result<Option<Network>> {
        // Watched before it is read, so no change falls between the two.
        if self.network.is_none() {
            self.network = Some(NetworkWatch::new(signal)?);
        }
        network::current()
    }
}

/// Shell names found for apps, so a listing looks each app up once rather than on every
/// window event.
#[derive(Default)]
struct Names(HashMap<AppKey, Option<String>>);

impl Names {
    fn get(&mut self, key: &AppKey, window: &apps::AppWindow) -> Option<String> {
        if let Some(name) = self.0.get(key) {
            return name.clone();
        }
        if self.0.len() >= MAX_NAMES {
            self.0.clear();
        }
        let name = shell::app_item(window.app_id.as_deref(), window.exe.as_deref());
        self.0.insert(key.clone(), name.clone());
        name
    }
}
