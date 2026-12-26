//! The notifications Windows keeps, read and dismissed (ADR 0031).

use windows::Foundation::DateTime;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

use crate::Result;
use crate::error::Context;

/// The most read at once, the newest first.
const MOST: usize = 200;
/// The longest line kept, in characters.
const MOST_LETTERS: usize = 300;
/// Of a second, in the units Windows counts time in.
const TICKS: u64 = 10_000_000;

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    /// The app user model id of the program it is from; empty when that is gone.
    pub app_id: String,
    pub app: String,
    pub title: String,
    pub body: String,
    /// How long ago it came, in seconds.
    pub age: u64,
}

/// Those that are there, the newest first; `None` when Windows' privacy settings forbid it.
/// Waits for Windows, so not for the thread of a window.
pub fn all() -> Result<Option<Vec<Notice>>> {
    const READ: &str = "read the notifications";
    let listener = UserNotificationListener::Current().context(READ)?;
    let access = listener.GetAccessStatus().context(READ)?;
    if access == UserNotificationListenerAccessStatus::Denied {
        return Ok(None);
    }
    let found = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .and_then(|found| found.join())
        .context(READ)?;
    // SAFETY: no arguments.
    let now = unsafe { GetSystemTimeAsFileTime() };
    let now = u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime);
    // One that cannot be read, as of a program that was removed, is left out.
    let mut notices: Vec<Notice> = found
        .into_iter()
        .filter_map(|one| read(&one, now).ok())
        .collect();
    notices.sort_by_key(|notice| notice.age);
    notices.truncate(MOST);
    Ok(Some(notices))
}

fn read(one: &UserNotification, now: u64) -> windows::core::Result<Notice> {
    let DateTime { universal_time: at } = one.CreationTime()?;
    let app = one.AppInfo();
    let binding = one
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut lines = binding.GetTextElements()?.into_iter().filter_map(|line| {
        let line = tidy(&line.Text().ok()?.to_string_lossy());
        (!line.is_empty()).then_some(line)
    });
    Ok(Notice {
        id: one.Id()?,
        app_id: app
            .as_ref()
            .ok()
            .and_then(|app| app.AppUserModelId().ok())
            .map_or_else(String::new, |id| id.to_string_lossy()),
        app: app
            .and_then(|app| app.DisplayInfo()?.DisplayName())
            .map_or_else(|_| String::new(), |name| tidy(&name.to_string_lossy())),
        title: lines.next().unwrap_or_default(),
        body: lines.collect::<Vec<_>>().join(" "),
        age: now.saturating_sub(at.max(0) as u64) / TICKS,
    })
}

/// On one line and not too long.
fn tidy(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(MOST_LETTERS).collect()
}

/// Takes one out of the list, here and in Windows.
pub fn dismiss(id: u32) -> Result<()> {
    UserNotificationListener::Current()
        .and_then(|listener| listener.RemoveNotification(id))
        .context("dismiss a notification")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_put_on_one_line_and_cut() {
        assert_eq!(tidy(" a\r\n b\tc "), "a b c");
        assert_eq!(tidy(&"я".repeat(1000)).chars().count(), MOST_LETTERS);
    }

    #[test]
    fn the_notifications_can_be_asked_for() {
        // A build machine may have none, or forbid it.
        if let Ok(Some(notices)) = all() {
            assert!(notices.is_sorted_by_key(|notice| notice.age));
        }
    }
}
