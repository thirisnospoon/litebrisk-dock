//! The process that draws the pictures: this executable started with [`WALLPAPER`]. It reads
//! one line, a [`Job`], from its standard input, writes `<moment>.png` for each picture into the
//! wallpaper folder and the moment to its standard output once the file is whole, and ends. Before
//! the first picture it says how far it is, as `42%`.
//!
//! The graphics card gets the work in pieces of about a millisecond with pauses between them, so
//! that nothing else has to wait for it. The pauses are short only while someone waits for the
//! first picture.

use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use platform::compression::{Method, pack, unpack};
use platform::compute::{Card, Cell, Program, Room, whole};
use platform::pictures::Png;
use platform::process;
use platform::shell::Apartment;
use scenery::shaders::{self, Pass};
use scenery::shape::{self, HEIGHTS, Header, ROWS, SHADOWS};
use scenery::{Job, Scene, terrain};

use super::sharpen::Sharpen;
use crate::product;

/// The argument that makes this process draw.
pub(crate) const WALLPAPER: &str = "--wallpaper";
/// Across a strip, how much is drawn at once; and on the side of a height map.
const PIECE: u32 = 128;
const HEIGHT_PIECE: u32 = 256;
/// The shaders work on squares of this many points.
const GROUP: u32 = 8;
/// A pause is this many times as long as the piece before it, and no shorter than [`PAUSE`].
/// A piece takes longer when something else uses the card, and then the pauses do, too.
const REST: u32 = 20;
const PAUSE: Duration = Duration::from_millis(15);
const LONGEST_PAUSE: Duration = Duration::from_millis(400);
/// While someone waits: half of the card's time is left for the rest of the screen.
const SHORT_REST: u32 = 1;
const SHORT_PAUSE: Duration = Duration::from_millis(1);
/// How much of the way to the first picture is behind once the ground is there, the maps are and
/// the shape is, in percent.
const GROUND: f32 = 45.0;
const MAPS: f32 = 60.0;
const SHAPE: f32 = 92.0;

type Failed = Box<dyn std::error::Error>;

pub(crate) fn run() -> ExitCode {
    let (data, log) = product::open("dock");
    let mut line = String::new();
    let job = io::stdin()
        .read_line(&mut line)
        .ok()
        .and_then(|_| Job::from_line(line.trim_end()));
    let (Some(job), Some(data)) = (job, data) else {
        return ExitCode::from(2);
    };
    if !job.eager {
        process::work_in_background();
    }
    match draw(&job, &data.wallpaper()) {
        Ok(done) => {
            log.info(format_args!("wallpaper: {done}"));
            ExitCode::SUCCESS
        }
        Err(error) => {
            log.warn(format_args!("wallpaper: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// What was done, for the log.
struct Done {
    pictures: usize,
    busy: Duration,
}

impl Display for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} pictures, the graphics card was busy for {} ms",
            self.pictures,
            self.busy.as_millis()
        )
    }
}

fn draw(job: &Job, folder: &Path) -> Result<Done, Failed> {
    let _apartment = Apartment::enter()?;
    fs::create_dir_all(folder)?;
    let mut painter = Painter::new(job)?;
    let header = Header::new(job.scene, job.width, job.height);
    let path = folder.join(job.scene.shape_file());
    if !is_whole(&header, &path) {
        painter.shape(&header, &path)?;
    }
    painter.say(SHAPE);
    painter.pictures(&header, &path, job, folder)?;
    if !job.eager {
        // Kept for one who tries them all, and large.
        for other in Scene::ALL.into_iter().filter(|&other| other != job.scene) {
            // Most are not there.
            let _ = fs::remove_file(folder.join(other.shape_file()));
        }
    }
    Ok(Done {
        pictures: job.pictures.len(),
        busy: painter.busy,
    })
}

/// Whether the file at `path` is the shape for `header`. It got its name when it was whole.
fn is_whole(header: &Header, path: &Path) -> bool {
    File::open(path).is_ok_and(|mut file| header.matches(&mut file).unwrap_or(false))
}

/// The graphics card, given its work in small pieces.
struct Painter {
    card: Card,
    scene: Scene,
    shaders: Vec<u8>,
    busy: Duration,
    /// Someone waits.
    eager: bool,
    said: u32,
}

impl Painter {
    fn new(job: &Job) -> Result<Self, Failed> {
        let mut shaders = vec![0; shaders::size()];
        unpack(shaders::PACKED, Method::Small, &mut shaders)?;
        Ok(Self {
            card: Card::new()?,
            scene: job.scene,
            shaders,
            busy: Duration::ZERO,
            eager: job.eager,
            said: 0,
        })
    }

    /// Tells the one who waits how far it is.
    fn say(&mut self, percent: f32) {
        let percent = percent as u32;
        if self.eager && percent > self.said {
            self.said = percent;
            // Without a dock that listens this process ends soon.
            let _ = writeln!(io::stdout(), "{percent}%");
        }
    }

    fn program(&self, pass: Pass) -> platform::Result<Program> {
        self.card
            .program(shaders::code(&self.shaders, self.scene, pass))
    }

    fn piece(
        &mut self,
        program: &Program,
        numbers: &[&[[f32; 4]]],
        inputs: &[&Room],
        outputs: &[&Room],
        (width, height): (u32, u32),
    ) -> platform::Result<()> {
        let groups = (width.div_ceil(GROUP), height.div_ceil(GROUP));
        let took = self.card.run(program, numbers, inputs, outputs, groups)?;
        self.busy += took;
        thread::sleep(if self.eager {
            (took * SHORT_REST).clamp(SHORT_PAUSE, LONGEST_PAUSE)
        } else {
            (took * REST).clamp(PAUSE, LONGEST_PAUSE)
        });
        Ok(())
    }

    /// Computes the shape and writes it to `path`.
    fn shape(&mut self, header: &Header, path: &Path) -> Result<(), Failed> {
        let grids = self.grids()?;
        self.say(GROUND);
        let shadows = self.height_map(&grids, SHADOWS, false)?;
        let heights = self.height_map(&grids, HEIGHTS, false)?;
        let hollows = self.height_map(&grids, SHADOWS, true)?;
        drop(grids);
        self.say(MAPS);

        let unfinished = path.with_extension("tmp");
        let mut file = BufWriter::new(File::create(&unfinished)?);
        header.write(&mut file)?;
        let mut bytes = Vec::new();
        self.card
            .read(&shadows, |row| bytes.extend_from_slice(row))?;
        drop(shadows);
        shape::write_block(&mut file, &pack(&bytes, Method::Fast)?)?;

        let program = self.program(Pass::Shape)?;
        let points = self.card.bytes(header.strip(), true)?;
        for (first, rows) in header.strips() {
            for left in (0..header.width).step_by(PIECE as usize) {
                let numbers = place(header, left, first);
                self.piece(
                    &program,
                    &[&numbers],
                    &[&heights, &hollows],
                    &[&points],
                    (PIECE, rows),
                )?;
            }
            bytes.clear();
            self.card
                .read(&points, |row| bytes.extend_from_slice(row))?;
            shape::write_block(&mut file, &pack(&bytes, Method::Fast)?)?;
            let part = (first + rows) as f32 / header.height as f32;
            self.say(MAPS + (SHAPE - MAPS) * part);
        }
        file.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        fs::rename(unfinished, path)?;
        Ok(())
    }

    fn grids(&self) -> platform::Result<Grids> {
        let mut grids = Grids::default();
        let scene = self.scene;
        let ground: Vec<terrain::Grid> = if self.eager {
            thread::scope(|scope| {
                let started: Vec<_> = (0..terrain::count(scene))
                    .map(|index| scope.spawn(move || terrain::grid(scene, index)))
                    .collect();
                let done = started.into_iter().map(|one| one.join());
                done.collect::<Result<_, _>>()
            })
            .expect("the ground is made of constants")
        } else {
            (0..terrain::count(scene))
                .map(|index| terrain::grid(scene, index))
                .collect()
        };
        for (index, grid) in ground.into_iter().enumerate() {
            let side = terrain::SIDE as u32;
            let heights = self.card.grid(side, Cell::Number, false)?;
            let bytes: Vec<u8> = grid.heights.iter().flat_map(|h| h.to_ne_bytes()).collect();
            self.card.fill(&heights, &bytes);
            let hollows = self.card.grid(side, Cell::Four, false)?;
            let bytes: Vec<u8> = grid
                .hollows
                .iter()
                .flat_map(|four| four.map(|part| part.cast_unsigned()))
                .collect();
            self.card.fill(&hollows, &bytes);
            let [x, z, size] = grid.place;
            grids.places[index] = [x, z, size, side as f32];
            grids.heights.push(heights);
            grids.hollows.push(hollows);
        }
        Ok(grids)
    }

    /// The map of heights, or of `hollows`, in the camera's own measure.
    fn height_map(&mut self, grids: &Grids, side: u32, hollows: bool) -> platform::Result<Room> {
        let program = self.program(Pass::Heights)?;
        let cell = if hollows { Cell::Four } else { Cell::Number };
        let map = self.card.grid(side, cell, !hollows && side == SHADOWS)?;
        // The pass has a place for each kind; the other one is not written.
        let other = self.card.grid(
            GROUP,
            if hollows { Cell::Number } else { Cell::Four },
            false,
        )?;
        let outputs = if hollows {
            [&other, &map]
        } else {
            [&map, &other]
        };
        // A landscape without grids leaves the places empty, which reads as flat ground.
        let inputs: Vec<&Room> = grids.heights.iter().chain(&grids.hollows).collect();
        for top in (0..side).step_by(HEIGHT_PIECE as usize) {
            for left in (0..side).step_by(HEIGHT_PIECE as usize) {
                let corner = [
                    whole(left),
                    whole(top),
                    side as f32,
                    whole(u32::from(hollows)),
                ];
                let numbers = [corner, grids.places[0], grids.places[1], grids.places[2]];
                self.piece(
                    &program,
                    &[&numbers],
                    &inputs,
                    &outputs,
                    (HEIGHT_PIECE, HEIGHT_PIECE),
                )?;
            }
        }
        Ok(map)
    }

    /// Draws the pictures of `job` on the shape at `path`.
    fn pictures(
        &mut self,
        header: &Header,
        path: &Path,
        job: &Job,
        folder: &Path,
    ) -> Result<(), Failed> {
        let program = self.program(Pass::Light)?;
        let mut file = BufReader::new(File::open(path)?);
        header.matches(&mut file)?;
        let mut bytes = vec![0; (SHADOWS * SHADOWS * 4) as usize];
        read_block(&mut file, &mut bytes)?;
        let heights = self.card.grid(SHADOWS, Cell::Number, false)?;
        self.card.fill(&heights, &bytes);
        let strips = file.stream_position()?;

        let points = self.card.bytes(header.strip(), false)?;
        let row = header.width as usize * 4;
        let colors = self.card.bytes(row * ROWS as usize, true)?;
        bytes = vec![0; header.strip()];
        for picture in &job.pictures {
            file.seek(io::SeekFrom::Start(strips))?;
            let named =
                |kind: &str| -> PathBuf { folder.join(format!("{}.{kind}", picture.moment)) };
            let unfinished = named("tmp");
            let size = (header.width, header.height);
            let mut png = Png::create(&unfinished.to_string_lossy(), size)?;
            let mut sharpen = Sharpen::new(header.width);
            for (first, rows) in header.strips() {
                read_block(&mut file, &mut bytes)?;
                self.card.fill(&points, &bytes);
                for left in (0..header.width).step_by(PIECE as usize) {
                    let numbers = place(header, left, first);
                    self.piece(
                        &program,
                        &[&numbers, &picture.light.0],
                        &[&heights, &points],
                        &[&colors],
                        (PIECE, rows),
                    )?;
                }
                let mut written = Ok(());
                self.card.read(&colors, |all| {
                    written = png.write(sharpen.push(&all[..row * rows as usize]));
                })?;
                written?;
                let part = (first + rows) as f32 / header.height as f32;
                self.say(SHAPE + (100.0 - SHAPE) * part);
            }
            png.write(sharpen.finish())?;
            png.finish()?;
            fs::rename(unfinished, named("png"))?;
            writeln!(io::stdout(), "{}", picture.moment)?;
            if std::mem::take(&mut self.eager) {
                process::work_in_background();
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Grids {
    heights: Vec<Room>,
    hollows: Vec<Room>,
    places: [[f32; 4]; 3],
}

/// The constants of a piece of the picture whose corner is at `left` and `first`.
fn place(header: &Header, left: u32, first: u32) -> [[f32; 4]; 2] {
    [
        [
            whole(left),
            whole(first),
            whole(first),
            whole(header.samples()),
        ],
        [header.width as f32, header.height as f32, 0.0, 0.0],
    ]
}

fn read_block(from: &mut impl Read, into: &mut [u8]) -> Result<(), Failed> {
    // Bytes that do not get smaller are stored as they are, with a little around them.
    let packed = shape::read_block(from, into.len() + into.len() / 8 + 1024)?;
    unpack(&packed, Method::Fast, into)?;
    Ok(())
}
