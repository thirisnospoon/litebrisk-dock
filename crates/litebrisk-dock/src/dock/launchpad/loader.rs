//! Icons come from a helper: this executable started with [`ICONS`], which lives only while
//! icons are being loaded.
//!
//! The shell keeps what it needed for an icon in the process that asked, some 30 MB for a
//! computer's programs, and has no call to give it back; ending the process does. A faulty
//! icon handler of another program also ends the helper and not the dock.
//!
//! Requests go to the helper's standard input as an id and a size, answers come from its
//! standard output as the request with the picture's width, height and pixels; both zero when
//! there is none. Numbers are 32 bits, little endian.

use std::io::{self, PipeWriter, Read, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use platform::process::{Child, Job};
use platform::shell::{self, Apartment, Pixels};

use super::icons::{Key, shell_name};

pub(crate) const ICONS: &str = "--icons";
/// Threads that load icons. The shell takes tens of milliseconds for one it has not shown
/// lately and works on several at once; more than four gain little.
const LOADERS: usize = 4;
/// Ids are paths or shorter.
pub(super) const MAX_ID: u32 = 4096;
const MAX_EDGE: u32 = 256;

/// An answer: the icon, or that there is none.
pub(super) type Answer = (Key, Option<Pixels>);

/// Starts loading what comes through the sender returned; ends, with the helper, when that is
/// dropped. `answer` gets one answer for each request, on another thread. With `quiet` the
/// helper only takes processor time nothing else wants. `failed` hears once why there is no helper.
pub(super) fn start(
    quiet: bool,
    answer: impl Fn(Answer) + Clone + Send + 'static,
    failed: impl FnOnce(String) + Send + 'static,
) -> io::Result<Sender<Key>> {
    let (requests, wanted) = mpsc::channel::<Key>();
    thread::Builder::new().name("icons".into()).spawn(move || {
        let mut helper: Option<Helper> = None;
        let mut failed = Some(failed);
        for key in wanted {
            // One that has ended, by a fault in an icon handler, is replaced. What it had
            // been asked is answered with nothing, so the fault does not repeat.
            if helper.as_mut().is_some_and(|helper| helper.ask(&key)) {
                continue;
            }
            helper = Helper::start(quiet, answer.clone())
                .map_err(|error| failed.take().map(|failed| failed(error)))
                .ok();
            if !helper.as_mut().is_some_and(|helper| helper.ask(&key)) {
                answer((key, None));
            }
        }
    })?;
    Ok(requests)
}

/// The requests not answered yet; none once the helper has ended.
type Pending = Mutex<Option<Vec<Key>>>;

struct Helper {
    requests: PipeWriter,
    pending: Arc<Pending>,
    /// Dropping it ends the helper, busy or not.
    _job: Job,
}

impl Helper {
    fn start(quiet: bool, answer: impl Fn(Answer) + Send + 'static) -> Result<Self, String> {
        let job = Job::new().map_err(|error| error.to_string())?;
        let (_, requests, answers) =
            Child::spawn_self_piped(&job, &[ICONS], quiet).map_err(|error| error.to_string())?;
        let pending = Arc::new(Mutex::new(Some(Vec::new())));
        let shared = Arc::clone(&pending);
        thread::Builder::new()
            .name("icon answers".into())
            .spawn(move || pass_on(answers, &shared, answer))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            requests,
            pending,
            _job: job,
        })
    }

    /// Returns `false` when the helper has ended and the request will not be answered.
    fn ask(&mut self, key: &Key) -> bool {
        match lock(&self.pending).as_mut() {
            Some(pending) => pending.push(key.clone()),
            None => return false,
        }
        // When this fails the helper is ending, and `pass_on` answers what is pending.
        let _ = self.requests.write_all(&encode_request(key));
        true
    }
}

/// Passes the answers on until the helper ends or says something else, then answers the rest.
fn pass_on(mut answers: impl Read, pending: &Pending, answer: impl Fn(Answer)) {
    while let Some((key, pixels)) = read_answer(&mut answers) {
        let asked = lock(pending).as_mut().is_some_and(|pending| {
            let at = pending.iter().position(|asked| *asked == key);
            at.map(|at| pending.swap_remove(at)).is_some()
        });
        if !asked {
            break;
        }
        answer((key, pixels));
    }
    let left = lock(pending).take();
    for key in left.into_iter().flatten() {
        answer((key, None));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The helper: loads icons until its input ends.
pub(crate) fn run() -> ExitCode {
    let (queue, wanted) = mpsc::channel();
    let wanted = Arc::new(Mutex::new(wanted));
    for _ in 0..LOADERS {
        let wanted = Arc::clone(&wanted);
        if thread::Builder::new().spawn(move || load(&wanted)).is_err() {
            return ExitCode::FAILURE;
        }
    }
    let mut input = io::stdin().lock();
    while let Some(key) = read_request(&mut input) {
        if queue.send(key).is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn load(wanted: &Mutex<Receiver<Key>>) {
    // Without COM every call below fails, which is answered as no icon.
    let _apartment = Apartment::enter();
    loop {
        // One thread waits for the next request while the others load or wait for the lock.
        let Ok(key) = lock(wanted).recv() else {
            return;
        };
        let icon = shell::icon(&shell_name(&key.0), key.1).ok();
        let answer = encode_answer(&key, icon.as_ref());
        let mut output = io::stdout().lock();
        if output
            .write_all(&answer)
            .and_then(|()| output.flush())
            .is_err()
        {
            return;
        }
    }
}

fn encode_request((id, size): &Key) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 8);
    out.extend((id.len() as u32).to_le_bytes());
    out.extend(id.as_bytes());
    out.extend(size.to_le_bytes());
    out
}

fn read_request(input: &mut impl Read) -> Option<Key> {
    let length = read_number(input).filter(|&length| length <= MAX_ID)?;
    let mut id = vec![0; length as usize];
    input.read_exact(&mut id).ok()?;
    Some((String::from_utf8(id).ok()?, read_number(input)?))
}

fn encode_answer(key: &Key, icon: Option<&Pixels>) -> Vec<u8> {
    let mut out = encode_request(key);
    let (width, height, data) = icon.map_or((0, 0, &[][..]), |icon| {
        (icon.width, icon.height, &icon.data[..])
    });
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    out.extend(data);
    out
}

fn read_answer(input: &mut impl Read) -> Option<Answer> {
    let key = read_request(input)?;
    let (width, height) = (read_number(input)?, read_number(input)?);
    if width > MAX_EDGE || height > MAX_EDGE {
        return None;
    }
    if width == 0 || height == 0 {
        return Some((key, None));
    }
    let mut data = vec![0; width as usize * height as usize * 4];
    input.read_exact(&mut data).ok()?;
    let pixels = Pixels {
        width,
        height,
        data,
    };
    Some((key, Some(pixels)))
}

fn read_number(input: &mut impl Read) -> Option<u32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> Key {
        (id.to_owned(), 64)
    }

    fn icon() -> Pixels {
        Pixels {
            width: 2,
            height: 1,
            data: (0..8).collect(),
        }
    }

    /// What `answers` leads to when `asked` was asked.
    fn passed_on(asked: &[Key], answers: &[u8]) -> Vec<Answer> {
        let pending = Mutex::new(Some(asked.to_vec()));
        let (out, passed) = mpsc::channel();
        pass_on(answers, &pending, |answer| out.send(answer).unwrap());
        assert!(lock(&pending).is_none(), "it takes no more requests");
        drop(out);
        passed.iter().collect()
    }

    #[test]
    fn answers_are_passed_on_in_the_order_they_come() {
        let mut answers = encode_answer(&key("ключ"), Some(&icon()));
        answers.extend(encode_answer(&key("a"), None));
        assert_eq!(
            passed_on(&[key("a"), key("ключ")], &answers),
            [(key("ключ"), Some(icon())), (key("a"), None)]
        );
    }

    #[test]
    fn a_helper_that_ends_early_leaves_nothing_unanswered() {
        let whole = encode_answer(&key("a"), Some(&icon()));
        for cut in 0..whole.len() {
            assert_eq!(passed_on(&[key("a")], &whole[..cut]), [(key("a"), None)]);
        }
    }

    #[test]
    fn an_answer_nobody_asked_for_or_too_large_ends_it() {
        let other = encode_answer(&key("b"), Some(&icon()));
        assert_eq!(passed_on(&[key("a")], &other), [(key("a"), None)]);
        let mut large = encode_request(&key("a"));
        large.extend(u32::MAX.to_le_bytes());
        large.extend(u32::MAX.to_le_bytes());
        assert_eq!(passed_on(&[key("a")], &large), [(key("a"), None)]);
        assert!(read_request(&mut &u32::MAX.to_le_bytes()[..]).is_none());
    }
}
