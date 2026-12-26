//! The page of notifications: by program, the one with the newest first (ADR 0031).

use platform::notices::Notice;

use super::page::{
    BODY, BUTTON, FOOTER, HEADER, INSIDE, PAD, Page, ROW, SMALL, STRONG, Side, TITLE, Target,
    WIDTH, rect, text as piece,
};
use crate::dock::style;

/// The name of a program over its notifications, and one of them.
const APP: f32 = 30.0;
const NOTICE: f32 = 54.0;
/// The room for them, the same on every page, so the panel does not jump.
const ROOM: f32 = 8.0 * NOTICE;

#[derive(Debug, Default)]
pub(super) struct Notices {
    /// Whether Windows has answered.
    known: bool,
    refused: bool,
    /// In the order they are shown.
    all: Vec<Notice>,
    /// Which page shows.
    at: usize,
}

impl Notices {
    pub(super) fn receive(&mut self, found: Option<Vec<Notice>>) {
        self.known = true;
        self.refused = found.is_none();
        self.all = by_program(found.unwrap_or_default());
        self.at = self.at.min(self.starts().len() - 1);
    }

    pub(super) fn app_of(&self, id: u32) -> Option<String> {
        let notice = self.all.iter().find(|notice| notice.id == id)?;
        (!notice.app_id.is_empty()).then(|| notice.app_id.clone())
    }

    /// Takes them off the page before Windows says they are gone.
    pub(super) fn forget(&mut self, ids: &[u32]) {
        self.all.retain(|notice| !ids.contains(&notice.id));
        self.at = self.at.min(self.starts().len() - 1);
    }

    pub(super) fn turn(&mut self, by: i32) {
        let last = self.starts().len() - 1;
        self.at = self.at.saturating_add_signed(by as isize).min(last);
    }

    /// Where each page begins. There is always a first.
    fn starts(&self) -> Vec<usize> {
        let mut starts = vec![0];
        let mut used = 0.0;
        for at in 0..self.all.len() {
            let begins =
                |from: usize| at == from || !same_program(&self.all[at - 1], &self.all[at]);
            let from = *starts.last().unwrap_or(&0);
            let height = NOTICE + if begins(from) { APP } else { 0.0 };
            if used + height > ROOM {
                starts.push(at);
                used = NOTICE + APP;
            } else {
                used += height;
            }
        }
        starts
    }

    pub(super) fn page(&self) -> Page {
        let mut page = Page::default();
        page.button(PAD - 6.0, 14.0, style::BACK_GLYPH, Target::Back);
        page.text(
            "Notifications".into(),
            TITLE,
            PAD + 30.0,
            28.0,
            style::TEXT_COLOR,
        );
        if !self.all.is_empty() {
            let at = (WIDTH - PAD, 28.0);
            page.put("Clear all".into(), BODY, at, Side::Right, style::TEXT_COLOR);
            page.target(
                rect(WIDTH - PAD - 66.0, 14.0, 74.0, BUTTON),
                Target::Dismiss(self.all.iter().map(|notice| notice.id).collect()),
            );
        }
        let words = if self.refused {
            "Windows' privacy settings do not let programs read them"
        } else if self.known {
            "No notifications"
        } else {
            ""
        };
        if self.all.is_empty() {
            let at = (WIDTH / 2.0, HEADER + ROOM / 2.0);
            page.put(words.into(), SMALL, at, Side::Middle, style::DAY_COLOR);
        }
        let starts = self.starts();
        let from = starts[self.at];
        let to = starts.get(self.at + 1).copied().unwrap_or(self.all.len());
        let mut top = HEADER;
        for (at, notice) in self.all[..to].iter().enumerate().skip(from) {
            if at == from || !same_program(&self.all[at - 1], notice) {
                self.program(&mut page, notice, top);
                top += APP;
            }
            show(&mut page, notice, top);
            top += NOTICE;
        }

        let top = HEADER + ROOM + 8.0;
        page.line(top);
        let middle = top + FOOTER / 2.0;
        let words = "Open Windows' list";
        page.text(words.into(), SMALL, PAD, middle, style::DAY_COLOR);
        page.target(rect(PAD - 8.0, top + 7.0, 122.0, 30.0), Target::WindowsList);
        let after = self.all.len() - to;
        if after > 0 {
            let at = (WIDTH - PAD, middle);
            let words = format!("{after} more");
            page.put(words, BODY, at, Side::Right, style::TEXT_COLOR);
            page.target(
                rect(WIDTH - PAD - 80.0, top + 7.0, 88.0, 30.0),
                Target::MoreNotices,
            );
        }
        page.height = top + FOOTER;
        page
    }

    /// The name, and the button that dismisses all the program has to say.
    fn program(&self, page: &mut Page, of: &Notice, top: f32) {
        let middle = top + ROW / 2.0;
        let name = if of.app.is_empty() {
            "Unknown program"
        } else {
            &of.app
        };
        let most = INSIDE - BUTTON;
        page.pieces.push(piece(
            name.to_owned(),
            STRONG,
            (PAD, middle),
            Side::Left,
            most,
            style::DAY_COLOR,
        ));
        let ids = self.all.iter().filter(|notice| same_program(notice, of));
        page.button(
            WIDTH - PAD - BUTTON + 4.0,
            middle - BUTTON / 2.0,
            style::CLOSE_GLYPH,
            Target::Dismiss(ids.map(|notice| notice.id).collect()),
        );
    }
}

fn show(page: &mut Page, notice: &Notice, top: f32) {
    let (first, second) = (top + 17.0, top + 36.0);
    let at = (WIDTH - PAD, first);
    page.put(age(notice.age), SMALL, at, Side::Right, style::DAY_COLOR);
    let title = if notice.title.is_empty() {
        "Notification"
    } else {
        &notice.title
    };
    page.pieces.push(piece(
        title.to_owned(),
        BODY,
        (PAD, first),
        Side::Left,
        INSIDE - 56.0,
        style::TEXT_COLOR,
    ));
    page.text(notice.body.clone(), SMALL, PAD, second, style::DAY_COLOR);
    page.target(
        rect(PAD - 8.0, top + 2.0, INSIDE + 16.0, NOTICE - 4.0),
        if notice.app_id.is_empty() {
            Target::Dismiss(vec![notice.id])
        } else {
            Target::Open(notice.id)
        },
    );
}

fn same_program(one: &Notice, other: &Notice) -> bool {
    one.app_id == other.app_id && one.app == other.app
}

/// Puts those of a program together, where its newest is.
fn by_program(mut rest: Vec<Notice>) -> Vec<Notice> {
    let mut sorted = Vec::with_capacity(rest.len());
    while let Some(first) = rest.first().cloned() {
        let (same, others) = rest.into_iter().partition(|one| same_program(one, &first));
        sorted.extend::<Vec<_>>(same);
        rest = others;
    }
    sorted
}

fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{} min", seconds / 60),
        3600..86_400 => format!("{} h", seconds / 3600),
        _ => format!("{} d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: u32, app: &str) -> Notice {
        Notice {
            id,
            app_id: app.into(),
            app: app.into(),
            title: format!("Title {id}"),
            body: "Text".into(),
            age: u64::from(id) * 60,
        }
    }

    fn ids(notices: &Notices) -> Vec<u32> {
        notices.all.iter().map(|notice| notice.id).collect()
    }

    #[test]
    fn programs_keep_together_where_their_newest_is() {
        let mut notices = Notices::default();
        notices.receive(Some(vec![notice(1, "a"), notice(2, "b"), notice(3, "a")]));
        assert_eq!(ids(&notices), [1, 3, 2]);
        assert_eq!(notices.app_of(2).as_deref(), Some("b"));
    }

    #[test]
    fn every_notification_can_be_reached() {
        let mut notices = Notices::default();
        let all = (0..40).map(|id| notice(id, if id % 3 == 0 { "a" } else { "b" }));
        notices.receive(Some(all.collect()));
        let mut seen = Vec::new();
        for _ in 0..notices.starts().len() {
            let page = notices.page();
            for (place, target) in &page.targets {
                assert!(place.right <= WIDTH && place.bottom <= page.height);
                if let Target::Open(id) = target {
                    seen.push(*id);
                    assert!(place.bottom <= HEADER + ROOM);
                }
            }
            notices.turn(1);
        }
        assert_eq!(seen, ids(&notices));
        notices.forget(&seen[5..]);
        assert_eq!((notices.at, notices.all.len()), (0, 5));
    }

    #[test]
    fn without_any_there_is_one_empty_page() {
        let mut notices = Notices::default();
        notices.receive(None);
        notices.turn(-1);
        notices.turn(1);
        assert!(notices.page().height > 0.0);
    }

    #[test]
    fn an_age_is_told_in_the_largest_unit() {
        assert_eq!(age(59), "now");
        assert_eq!(age(3599), "59 min");
        assert_eq!(age(90_000), "1 d");
    }
}
