//! The budget of the release build (docs/budget.md): size, startup, idle memory, idle CPU.
//!
//! The dock is started the way a user starts it, through the supervisor, with a data folder
//! of its own, and closed the way the user closes it, so the taskbar comes back. The taskbar
//! is hidden while the dock runs; a guard restores it whatever happens to the measurement.
//!
//! Startup is the time from the system's creation of the dock process to its window being
//! visible. The window is shown after the first commit, so this is the first frame up to the
//! few milliseconds the compositor takes to put it on screen.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use platform::RectPx;
use platform::event_loop;
use platform::window::{Event, Handler, Options as WindowOptions, Window, WindowRef};

use crate::{APP, Failure};

const MB: f64 = 1024.0 * 1024.0;
/// The dock's window class: how the dock is found from outside.
const DOCK_CLASS: &str = "LitebriskDock";
const DATA_VARIABLE: &str = "LITEBRISK_DOCK_DATA";
/// Launches measured for startup; the median is reported.
const START_RUNS: usize = 3;
/// Written once after the first start in an empty data folder; idle begins after it.
const GATHERED: &str = "launchpad.cache";
const GATHER_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the dock sits before idle memory and CPU are taken: icons load in this time.
const SETTLE: Duration = Duration::from_secs(5);
const IDLE_WINDOW: Duration = Duration::from_secs(10);
/// At most this many idle windows are tried for one without the pointer on the dock.
const QUIET_TRIES: usize = 4;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

struct Limit {
    key: &'static str,
    unit: &'static str,
    max: f64,
}

const LIMITS: [Limit; 6] = [
    Limit {
        key: "exe_size",
        unit: "MB",
        max: 3.0,
    },
    Limit {
        key: "start",
        unit: "ms",
        max: 150.0,
    },
    Limit {
        key: "dock_private_working_set",
        unit: "MB",
        max: 25.0,
    },
    Limit {
        key: "supervisor_private_working_set",
        unit: "MB",
        max: 3.0,
    },
    // No wakeups at all: a single cycle on the app's own threads while nothing happens is a
    // bug. Cycles, not CPU time: CPU time moves in clock ticks, so one short wakeup reads as
    // 15.6 ms or as nothing.
    Limit {
        key: "dock_idle_cycles",
        unit: "cycles",
        max: 0.0,
    },
    Limit {
        key: "supervisor_idle_cycles",
        unit: "cycles",
        max: 0.0,
    },
];

pub(crate) fn run(args: &[String]) -> Result<(), Failure> {
    let options = Options::parse(args)?;
    if options.build {
        build()?;
    }
    let exe = options
        .exe
        .unwrap_or_else(|| crate::root().join(format!("target/release/{APP}.exe")));
    let size = std::fs::metadata(&exe)
        .map_err(|e| {
            Failure::Broken(format!(
                "cannot read {}: {e} (build it, or pass --build)",
                exe.display()
            ))
        })?
        .len();
    if platform::window::find_visible(DOCK_CLASS).is_some() {
        return Err(Failure::Broken(
            "a dock is already running; exit it before measuring".into(),
        ));
    }
    println!("the taskbar is hidden while the dock is measured and comes back after");

    let mut starts = Vec::new();
    for _ in 0..START_RUNS {
        let mut dock = Launched::start(&exe)?;
        starts.push(dock.wait_for_window()?);
        dock.close()?;
    }

    let mut dock = Launched::start(&exe)?;
    dock.wait_for_window()?;
    dock.wait_for_programs()?;
    std::thread::sleep(SETTLE);
    let idle = dock.quiet_cpu()?;
    let dock_memory = stats(dock.dock)?;
    let supervisor_memory = stats(dock.supervisor.id())?;
    dock.close()?;

    starts.sort_by(f64::total_cmp);
    let measured = [
        ("exe_size", size as f64 / MB),
        ("start", starts[starts.len() / 2]),
        (
            "dock_private_working_set",
            dock_memory.private_working_set as f64 / MB,
        ),
        (
            "supervisor_private_working_set",
            supervisor_memory.private_working_set as f64 / MB,
        ),
        ("dock_idle_cycles", idle.dock as f64),
        ("supervisor_idle_cycles", idle.supervisor as f64),
    ];

    println!("{:<32} {:>10} {:>10}  unit", "", "measured", "limit");
    let mut over = Vec::new();
    for (key, value) in measured {
        let Some(limit) = LIMITS.iter().find(|l| l.key == key) else {
            continue;
        };
        let mark = if value > limit.max {
            over.push(key);
            "  OVER"
        } else {
            ""
        };
        println!(
            "{key:<32} {value:>10.1} {:>10.1}  {}{mark}",
            limit.max, limit.unit
        );
    }
    println!(
        "\nstart: median of {} launches: {:?} ms",
        starts.len(),
        starts.iter().map(|s| s.round()).collect::<Vec<_>>()
    );
    println!(
        "dock private commit: {:.1} MB",
        dock_memory.private_commit as f64 / MB
    );
    let own: Vec<String> = idle
        .threads
        .iter()
        .map(|(name, cycles)| format!("{name} {cycles}"))
        .collect();
    println!("dock threads, idle cycles: {}", own.join(", "));
    println!(
        "dock threads Windows started (thread pool, COM), idle: {} cycles",
        idle.system
    );
    if idle.disturbed {
        println!(
            "idle: every window was disturbed, by the pointer on the dock, a change of the \
             desktop's windows or a system broadcast such as the battery's; the lowest is shown"
        );
    }

    if over.is_empty() {
        Ok(())
    } else {
        Err(Failure::Check(format!(
            "budget: over the limit: {}",
            over.join(", ")
        )))
    }
}

struct Options {
    build: bool,
    exe: Option<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, Failure> {
        let mut options = Options {
            build: false,
            exe: None,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--build" => options.build = true,
                "--exe" => {
                    let path = args
                        .next()
                        .ok_or_else(|| Failure::Usage("--exe needs a path".into()))?;
                    options.exe = Some(PathBuf::from(path));
                }
                other => return Err(Failure::Usage(format!("unknown option `{other}`"))),
            }
        }
        Ok(options)
    }
}

fn build() -> Result<(), Failure> {
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--release", "--locked", "--package", APP])
        .current_dir(crate::root())
        .status()
        .map_err(|e| Failure::Broken(format!("cannot run cargo build: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Broken("the release build failed".into()))
    }
}

fn stats(pid: u32) -> Result<platform::process::Stats, Failure> {
    platform::process::stats(pid)
        .map_err(|e| Failure::Broken(format!("cannot measure process {pid}: {e}")))
}

/// Processor cycles used in one idle window.
struct Idle {
    /// By the dock's own threads, the ones it names.
    dock: u64,
    /// The same, by thread name.
    threads: Vec<(String, u64)>,
    /// By threads in the dock's process that Windows started. They wake on their own
    /// schedule (a thread pool worker retires after a while idle) and are reported, not
    /// limited.
    system: u64,
    supervisor: u64,
    /// Every window had the pointer on the dock, which makes it animate, a change in the
    /// desktop's windows, which the dock follows, or a message Windows sends to every window.
    disturbed: bool,
}

/// Hears what Windows tells every top-level window: a charger that comes and goes, new
/// display or regional settings. Such a message wakes both processes whatever they do.
struct Broadcasts(Rc<Cell<bool>>);

impl Handler for Broadcasts {
    fn event(&mut self, _window: WindowRef, event: Event) {
        if matches!(
            event,
            Event::PowerChanged
                | Event::DisplayChanged
                | Event::WorkAreaChanged
                | Event::ClockChanged
        ) {
            self.0.set(true);
        }
    }
}

impl Broadcasts {
    fn listen() -> Result<(Window<Self>, Rc<Cell<bool>>), Failure> {
        let heard = Rc::new(Cell::new(false));
        let options = WindowOptions {
            class: "LitebriskBudget",
            title: "",
            topmost: false,
            tool: true,
            no_activate: true,
            composited: false,
            click_through: false,
        };
        let window = Window::create(options, |_| Ok(Self(Rc::clone(&heard))))
            .map_err(|e| Failure::Broken(format!("cannot listen for broadcasts: {e}")))?;
        Ok((window, heard))
    }
}

/// A running supervisor and its dock. Dropping it ends both and puts the taskbar back.
struct Launched {
    exe: PathBuf,
    data: PathBuf,
    supervisor: Child,
    /// The dock's process id, once the supervisor has started it.
    dock: u32,
}

impl Launched {
    fn start(exe: &Path) -> Result<Self, Failure> {
        // The user's data folder stays untouched: measured runs keep theirs in a folder of
        // their own, removed by the next run.
        let data = std::env::temp_dir().join("litebrisk-dock-budget");
        let _ = std::fs::remove_dir_all(&data);
        let supervisor = Command::new(exe)
            .env(DATA_VARIABLE, &data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Failure::Broken(format!("cannot start {}: {e}", exe.display())))?;
        Ok(Launched {
            exe: exe.to_path_buf(),
            data,
            supervisor,
            dock: 0,
        })
    }

    /// Waits until the dock has gathered the launchpad's programs.
    fn wait_for_programs(&self) -> Result<(), Failure> {
        let deadline = Instant::now() + GATHER_TIMEOUT;
        while !self.data.join(GATHERED).exists() {
            if Instant::now() > deadline {
                return Err(Failure::Broken(format!(
                    "no {GATHERED} within {} s",
                    GATHER_TIMEOUT.as_secs()
                )));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Milliseconds from the dock process's creation to its visible window.
    fn wait_for_window(&mut self) -> Result<f64, Failure> {
        let deadline = Instant::now() + LAUNCH_TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.supervisor.try_wait() {
                return Err(Failure::Broken(format!(
                    "the supervisor exited during startup ({status}); is another copy running?"
                )));
            }
            if self.dock == 0 {
                let children = platform::process::children(self.supervisor.id())
                    .map_err(|e| Failure::Broken(format!("cannot list processes: {e}")))?;
                self.dock = children.first().copied().unwrap_or(0);
            }
            if self.dock != 0 && platform::window::find_visible(DOCK_CLASS).is_some() {
                let shown = SystemTime::now();
                let created = stats(self.dock)?.created;
                let elapsed = shown.duration_since(created).unwrap_or_default();
                return Ok(elapsed.as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(Failure::Broken(format!(
            "no dock window within {} s",
            LAUNCH_TIMEOUT.as_secs()
        )))
    }

    /// Cycles used in an idle window: without the pointer on the dock, where the dock animates
    /// for the input, and without windows opening, closing or coming to the front, which the
    /// dock follows. If every try was disturbed, the lowest is reported.
    fn quiet_cpu(&self) -> Result<Idle, Failure> {
        let mut lowest: Option<Idle> = None;
        let (_window, broadcast) = Broadcasts::listen()?;
        for _ in 0..QUIET_TRIES {
            clear_of_the_minute();
            let dock_before = threads(self.dock)?;
            let supervisor_before = stats(self.supervisor.id())?.cycles;
            event_loop::pump();
            broadcast.set(false);
            let end = Instant::now() + IDLE_WINDOW;
            let windows = desktop_windows();
            let foreground = platform::apps::foreground();
            let mut disturbed = false;
            while Instant::now() < end {
                std::thread::sleep(Duration::from_millis(100));
                disturbed |= pointer_on_dock() || platform::apps::foreground() != foreground;
            }
            event_loop::pump();
            disturbed |= desktop_windows() != windows || broadcast.get();
            let dock_after = threads(self.dock)?;
            let supervisor_after = stats(self.supervisor.id())?.cycles;
            let (threads, system) = cycles_between(&dock_before, &dock_after);
            let idle = Idle {
                dock: threads.iter().map(|(_, cycles)| cycles).sum(),
                threads,
                system,
                supervisor: supervisor_after.saturating_sub(supervisor_before),
                disturbed,
            };
            if !disturbed {
                return Ok(idle);
            }
            if lowest.as_ref().is_none_or(|l| idle.dock < l.dock) {
                lowest = Some(idle);
            }
        }
        lowest.ok_or_else(|| Failure::Broken("no idle window was measured".into()))
    }

    /// Closes the dock as the user's Exit does and waits for both processes to end.
    fn close(mut self) -> Result<(), Failure> {
        if !platform::window::request_close(DOCK_CLASS) {
            return Err(Failure::Broken("the dock window is gone".into()));
        }
        let deadline = Instant::now() + EXIT_TIMEOUT;
        while Instant::now() < deadline {
            match self.supervisor.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    return Err(Failure::Check(format!(
                        "the supervisor ended with {status} after the dock was closed"
                    )));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(Failure::Broken(format!("cannot wait for the dock: {e}"))),
            }
        }
        Err(Failure::Check(format!(
            "the dock did not exit within {} s of being closed",
            EXIT_TIMEOUT.as_secs()
        )))
    }
}

impl Drop for Launched {
    fn drop(&mut self) {
        // Ending the supervisor ends the dock through its job object.
        let _ = self.supervisor.kill();
        let _ = self.supervisor.wait();
        // Nothing to do when the dock exited cleanly; otherwise the journal it left in the
        // data folder puts the taskbar back.
        let restored = Command::new(&self.exe)
            .arg("--restore-taskbar")
            .env(DATA_VARIABLE, &self.data)
            .status();
        if !restored.is_ok_and(|s| s.success()) {
            eprintln!(
                "could not put the taskbar back; run `{} --restore-taskbar` with {DATA_VARIABLE}={}",
                self.exe.display(),
                self.data.display()
            );
        }
    }
}

fn threads(pid: u32) -> Result<Vec<platform::process::ThreadStats>, Failure> {
    platform::process::threads(pid)
        .map_err(|e| Failure::Broken(format!("cannot list the threads of {pid}: {e}")))
}

/// The windows the taskbar would show, to tell whether they changed.
fn desktop_windows() -> Vec<platform::apps::WindowId> {
    platform::apps::app_windows()
        .into_iter()
        .map(|window| window.id)
        .collect()
}

/// Cycles each named thread and all unnamed threads used between two samples. A thread that
/// started in between counts from zero; one that ended is left out, its last cycles unknown.
fn cycles_between(
    before: &[platform::process::ThreadStats],
    after: &[platform::process::ThreadStats],
) -> (Vec<(String, u64)>, u64) {
    let mut own = Vec::new();
    let mut system = 0;
    for thread in after {
        let start = before
            .iter()
            .find(|t| t.id == thread.id)
            .map_or(0, |t| t.cycles);
        let used = thread.cycles.saturating_sub(start);
        if thread.name.is_empty() {
            system += used;
        } else {
            own.push((thread.name.clone(), used));
        }
    }
    (own, system)
}

fn pointer_on_dock() -> bool {
    let Some(dock) = platform::window::find_visible(DOCK_CLASS) else {
        return false;
    };
    platform::window::pointer().is_some_and(|p| contains(dock, p.x, p.y))
}

fn contains(rect: RectPx, x: i32, y: i32) -> bool {
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// Waits, if needed, so that an idle window does not take in the minute turning: the clock
/// is redrawn then, a wakeup the budget allows (docs/budget.md). Time zones are offset by
/// whole minutes, so the minute turns at the same moment in UTC.
fn clear_of_the_minute() {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let into_minute = Duration::from_millis((since_epoch.as_millis() % 60_000) as u64);
    let left = Duration::from_secs(60).saturating_sub(into_minute);
    // A second after the turn the redraw is long done.
    let margin = Duration::from_secs(1);
    if left < IDLE_WINDOW + margin {
        std::thread::sleep(left + margin);
    }
}
