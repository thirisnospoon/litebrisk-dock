//! What keeps the PC busy.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

/// What one process has used so far, and holds now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used<P> {
    pub process: u32,
    /// The same for all processes of a program.
    pub program: P,
    pub cpu: Duration,
    /// In bytes.
    pub memory: u64,
}

/// What a program uses, all its processes together.
#[derive(Debug, Clone, PartialEq)]
pub struct Share<P> {
    pub program: P,
    /// Of all processors together, from 0 to 1.
    pub cpu: f32,
    pub memory: u64,
}

/// What each program used between two looks `passed` apart, on a PC with so many `processors`.
/// A process that was not there at the first look counts with its memory only.
#[must_use]
pub fn shares<P: Clone + Eq + Hash>(
    before: &[Used<P>],
    now: &[Used<P>],
    passed: Duration,
    processors: usize,
) -> Vec<Share<P>> {
    let known: HashMap<u32, &Used<P>> = before.iter().map(|used| (used.process, used)).collect();
    let all = passed.as_secs_f32() * processors.max(1) as f32;
    let mut programs: HashMap<&P, (Duration, u64)> = HashMap::new();
    for used in now {
        let spent = known
            .get(&used.process)
            // Windows gives the number of a process that ended to a new one.
            .filter(|before| before.program == used.program)
            .map_or(Duration::ZERO, |before| used.cpu.saturating_sub(before.cpu));
        let (cpu, memory) = programs.entry(&used.program).or_default();
        *cpu += spent;
        *memory += used.memory;
    }
    programs
        .into_iter()
        .map(|(program, (cpu, memory))| Share {
            program: program.clone(),
            cpu: if all > 0.0 {
                (cpu.as_secs_f32() / all).min(1.0)
            } else {
                0.0
            },
            memory,
        })
        .collect()
}

/// The `most` programs that use the processors most, without those that hardly do.
#[must_use]
pub fn busiest<P: Clone + Ord>(shares: &[Share<P>], most: usize) -> Vec<Share<P>> {
    const HARDLY: f32 = 0.01;
    let mut busy: Vec<Share<P>> = shares.iter().filter(|s| s.cpu >= HARDLY).cloned().collect();
    busy.sort_by(|a, b| {
        b.cpu
            .total_cmp(&a.cpu)
            .then_with(|| a.program.cmp(&b.program))
    });
    busy.truncate(most);
    busy
}

/// The `most` programs that hold the most memory.
#[must_use]
pub fn largest<P: Clone + Ord>(shares: &[Share<P>], most: usize) -> Vec<Share<P>> {
    let mut large = shares.to_vec();
    large.sort_by(|a, b| {
        b.memory
            .cmp(&a.memory)
            .then_with(|| a.program.cmp(&b.program))
    });
    large.truncate(most);
    large
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(process: u32, program: &'static str, millis: u64, memory: u64) -> Used<&'static str> {
        Used {
            process,
            program,
            cpu: Duration::from_millis(millis),
            memory,
        }
    }

    #[test]
    fn processes_of_a_program_count_together() {
        let before = [used(1, "browser", 1000, 5), used(2, "browser", 0, 5)];
        let now = [
            used(1, "browser", 1500, 6),
            used(2, "browser", 500, 7),
            used(3, "browser", 900, 1),
        ];
        let shares = shares(&before, &now, Duration::from_secs(1), 4);
        assert_eq!(shares.len(), 1);
        assert_eq!((shares[0].cpu, shares[0].memory), (0.25, 14));
    }

    #[test]
    fn a_number_used_again_is_another_process() {
        let before = [used(1, "old", 100, 1)];
        let now = [used(1, "new", 5000, 1)];
        let shares = shares(&before, &now, Duration::from_secs(1), 1);
        assert_eq!(shares[0].cpu, 0.0);
    }

    #[test]
    fn the_lists_are_sorted_and_short() {
        let share = |program, cpu, memory| Share {
            program,
            cpu,
            memory,
        };
        let all = [share("a", 0.001, 9), share("b", 0.5, 1), share("c", 0.7, 5)];
        let names = |list: Vec<Share<&'static str>>| -> Vec<_> {
            list.into_iter().map(|s| s.program).collect()
        };
        assert_eq!(names(busiest(&all, 5)), ["c", "b"]);
        assert_eq!(names(largest(&all, 2)), ["a", "c"]);
    }
}
