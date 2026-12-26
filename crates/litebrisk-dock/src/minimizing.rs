//! Windows' own minimize animation, off while the dock shows its own, and given back
//! (ADR 0022).

use platform::minimizing;
use store::{AnimationState, Journal, Loaded, Log};

/// Keeps the animation off while the dock runs.
#[derive(Debug)]
pub(crate) struct AnimationOwner(Journal<AnimationState>);

impl AnimationOwner {
    pub(crate) fn new(journal: Journal<AnimationState>) -> Self {
        Self(journal)
    }

    /// Turns it off, recording that it was on. Returns whether it is off.
    pub(crate) fn turn_off(&self, log: &Log) -> bool {
        let done = minimizing::is_animated()
            .map_err(|error| error.to_string())
            .and_then(|on| {
                if !on {
                    return Ok(());
                }
                self.0
                    .record_if_absent(&AnimationState { minimize: true })
                    .map_err(|error| error.to_string())?;
                minimizing::set_animated(false).map_err(|error| error.to_string())
            });
        done.inspect_err(|error| log.warn(format_args!("the minimize animation: {error}")))
            .is_ok()
    }

    /// Whether the user has it on: only then is it recorded.
    pub(crate) fn was_on(&self) -> bool {
        matches!(
            self.0.load(),
            Ok(Loaded::Present(AnimationState { minimize: true }))
        )
    }

    pub(crate) fn restore(&self, log: &Log) {
        restore(&self.0, log);
    }
}

/// Turns the animation back on if the dock turned it off.
pub(crate) fn restore(journal: &Journal<AnimationState>, log: &Log) {
    let on = match journal.load() {
        Ok(Loaded::Missing) => return,
        Ok(Loaded::Present(state)) => state.minimize,
        // Only one that was on is ever recorded.
        Ok(Loaded::Corrupt) | Err(_) => true,
    };
    if let Err(error) = minimizing::set_animated(on) {
        return log.error(format_args!("{error}; the journal is kept"));
    }
    match journal.clear() {
        Ok(()) => log.info(format_args!("minimize animation restored")),
        Err(error) => log.error(format_args!("{error}")),
    }
}
