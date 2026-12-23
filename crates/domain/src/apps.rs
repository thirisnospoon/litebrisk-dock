//! Which dock item each running window belongs to (ADR 0005, "Which app a window belongs
//! to").

/// What names an app: its AppUserModelID and the program it runs, either possibly unknown.
/// Both are kept lowercase, since Windows compares them ignoring case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct AppKey {
    app_id: Option<String>,
    exe: Option<String>,
}

impl AppKey {
    #[must_use]
    pub fn new(app_id: Option<&str>, exe: Option<&str>) -> Self {
        let clean = |text: Option<&str>| {
            text.map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_lowercase)
        };
        Self {
            app_id: clean(app_id),
            exe: clean(exe),
        }
    }

    #[must_use]
    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }

    #[must_use]
    pub fn exe(&self) -> Option<&str> {
        self.exe.as_deref()
    }

    /// A key that names nothing matches nothing: a pin whose target could not be read.
    #[must_use]
    pub fn is_known(&self) -> bool {
        self.app_id.is_some() || self.exe.is_some()
    }

    /// Two keys name the same app when both have an AppUserModelID and they are equal, or,
    /// when either lacks one, when both programs are known and equal.
    #[must_use]
    pub fn same_app(&self, other: &Self) -> bool {
        match (&self.app_id, &other.app_id) {
            (Some(a), Some(b)) => a == b,
            _ => matches!((&self.exe, &other.exe), (Some(a), Some(b)) if a == b),
        }
    }
}

/// Windows sorted onto the dock's items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrangement<W> {
    /// For each pin, its windows, front to back.
    pub pinned: Vec<Vec<W>>,
    /// Running apps that are not pinned, in the order they are shown.
    pub others: Vec<Other<W>>,
}

/// A running app that is not pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other<W> {
    pub key: AppKey,
    /// Front to back.
    pub windows: Vec<W>,
    /// How many of the pins it is shown after.
    pub after: usize,
}

/// Sorts `windows`, listed front to back, onto `pins` and running apps that are not pinned.
///
/// A window goes to the first pin of its app. The others keep the order they had in
/// `previous`, which has for each how many pins it was shown after, so an item does not move
/// when another app opens or closes; apps new since then follow everything, the one used
/// longest ago first, as they would have appeared had the dock been watching.
#[must_use]
pub fn arrange<W: Copy>(
    pins: &[AppKey],
    windows: &[(W, AppKey)],
    previous: &[(AppKey, usize)],
) -> Arrangement<W> {
    let mut pinned = vec![Vec::new(); pins.len()];
    let mut others: Vec<(AppKey, Vec<W>)> = Vec::new();
    for (window, key) in windows {
        if !key.is_known() {
            continue;
        }
        if let Some(pin) = pins.iter().position(|pin| pin.same_app(key)) {
            pinned[pin].push(*window);
        } else if let Some((_, group)) = others.iter_mut().find(|(other, _)| other.same_app(key)) {
            group.push(*window);
        } else {
            others.push((key.clone(), vec![*window]));
        }
    }
    let rank = |key: &AppKey| previous.iter().position(|(seen, _)| seen.same_app(key));
    // Front-to-back discovery order, reversed for the new apps, so the most recent ends last;
    // known apps first, in their previous order. The sort is stable.
    others.reverse();
    others.sort_by_key(|(key, _)| rank(key).unwrap_or(usize::MAX));
    let others = others
        .into_iter()
        .map(|(key, windows)| Other {
            after: rank(&key).map_or(pins.len(), |seen| previous[seen].1.min(pins.len())),
            key,
            windows,
        })
        .collect();
    Arrangement { pinned, others }
}

/// The places of `shown` and, among them, of the apps in `places` that are not running now, so
/// each comes back to where the user left it. Both have for each app how many pins it is shown
/// after, in the order they are shown.
#[must_use]
pub fn with_absent(shown: &[(AppKey, usize)], places: &[(AppKey, usize)]) -> Vec<(AppKey, usize)> {
    let mut all = shown.to_vec();
    let mut before: Option<&AppKey> = None;
    for (key, after) in places {
        if !all.iter().any(|(seen, _)| seen.same_app(key)) {
            let at = before
                .and_then(|before| all.iter().position(|(seen, _)| seen.same_app(before)))
                .map_or(0, |at| at + 1);
            all.insert(at, (key.clone(), *after));
        }
        before = Some(key);
    }
    all.sort_by_key(|(_, after)| *after);
    all
}

/// Where a place after `after` of the old pins is among the new ones: after the same pin, or,
/// when that is gone, after the nearest one before it that is left.
#[must_use]
pub fn moved_place<P: PartialEq>(after: usize, old: &[P], new: &[P]) -> usize {
    old.iter()
        .take(after)
        .rev()
        .find_map(|pin| new.iter().position(|other| other == pin))
        .map_or(0, |at| at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(app_id: &str) -> AppKey {
        AppKey::new(Some(app_id), None)
    }

    fn exe(path: &str) -> AppKey {
        AppKey::new(None, Some(path))
    }

    fn both(app_id: &str, path: &str) -> AppKey {
        AppKey::new(Some(app_id), Some(path))
    }

    #[test]
    fn ids_decide_when_both_sides_have_one() {
        let chrome = both("Chrome", r"C:\chrome.exe");
        let web_app = both("Chrome._crx_abc", r"C:\chrome.exe");
        assert!(!chrome.same_app(&web_app));
        assert!(chrome.same_app(&both("CHROME", r"c:\other.exe")));
    }

    #[test]
    fn programs_decide_when_an_id_is_missing() {
        let pin = both("Telegram.TelegramDesktop", r"C:\Telegram\Telegram.exe");
        assert!(pin.same_app(&exe(r"c:\telegram\TELEGRAM.EXE")));
        assert!(!pin.same_app(&exe(r"C:\other.exe")));
        assert!(!id("a").same_app(&exe("a")));
    }

    #[test]
    fn an_unknown_key_matches_nothing() {
        let unknown = AppKey::new(Some("  "), None);
        assert!(!unknown.is_known());
        assert!(!unknown.same_app(&AppKey::default()));
        let arranged = arrange(&[AppKey::default()], &[(1, unknown)], &[]);
        assert_eq!(arranged.pinned, vec![Vec::<i32>::new()]);
        assert!(arranged.others.is_empty());
    }

    #[test]
    fn windows_go_to_their_pin_in_front_to_back_order() {
        let pins = [id("a"), id("b")];
        let windows = [(1, id("b")), (2, id("a")), (3, id("B"))];
        let arranged = arrange(&pins, &windows, &[]);
        assert_eq!(arranged.pinned, vec![vec![2], vec![1, 3]]);
        assert!(arranged.others.is_empty());
    }

    #[test]
    fn a_pinned_app_twice_fills_the_first_pin() {
        let arranged = arrange(&[id("a"), id("a")], &[(1, id("a"))], &[]);
        assert_eq!(arranged.pinned, vec![vec![1], vec![]]);
    }

    fn shown(arranged: &Arrangement<i32>) -> Vec<(AppKey, Vec<i32>, usize)> {
        let others = arranged.others.iter();
        others
            .map(|o| (o.key.clone(), o.windows.clone(), o.after))
            .collect()
    }

    #[test]
    fn unpinned_apps_keep_their_places_between_the_pins() {
        let pins = [id("a"), id("b"), id("c")];
        let previous = [(id("x"), 1), (id("y"), 3)];
        let windows = [(1, id("z")), (2, id("y")), (3, id("x"))];
        assert_eq!(
            shown(&arrange(&pins, &windows, &previous)),
            vec![
                (id("x"), vec![3], 1),
                (id("y"), vec![2], 3),
                (id("z"), vec![1], 3)
            ]
        );
    }

    #[test]
    fn a_place_after_pins_that_are_gone_is_after_the_last() {
        let arranged = arrange(&[id("a")], &[(1, id("x"))], &[(id("x"), 4)]);
        assert_eq!(shown(&arranged), vec![(id("x"), vec![1], 1)]);
    }

    #[test]
    fn unpinned_apps_are_grouped() {
        let windows = [(1, id("x")), (2, id("y")), (3, id("x"))];
        let arranged = arrange(&[], &windows, &[]);
        assert_eq!(
            shown(&arranged),
            vec![(id("y"), vec![2], 0), (id("x"), vec![1, 3], 0)]
        );
    }

    #[test]
    fn unpinned_apps_keep_their_places() {
        let previous = [(id("x"), 0), (id("y"), 0)];
        // "y" is in front now and "z" is new: neither moves "x" from the first place.
        let windows = [(1, id("y")), (2, id("z")), (3, id("x"))];
        let arranged = arrange(&[], &windows, &previous);
        let order: Vec<AppKey> = arranged.others.into_iter().map(|other| other.key).collect();
        assert_eq!(order, vec![id("x"), id("y"), id("z")]);
    }

    #[test]
    fn a_closed_app_comes_back_to_its_place() {
        let pins = [id("a"), id("b")];
        let places = [(id("x"), 1), (id("y"), 1), (id("z"), 2)];
        // "y" is not running, and "new" was never placed.
        let shown_now = [(id("x"), 1), (id("z"), 2), (id("new"), 2)];
        let known = with_absent(&shown_now, &places);
        assert_eq!(
            known,
            [(id("x"), 1), (id("y"), 1), (id("z"), 2), (id("new"), 2)]
        );
        let windows = [(1, id("y")), (2, id("new")), (3, id("z")), (4, id("x"))];
        assert_eq!(
            shown(&arrange(&pins, &windows, &known)),
            vec![
                (id("x"), vec![4], 1),
                (id("y"), vec![1], 1),
                (id("z"), vec![3], 2),
                (id("new"), vec![2], 2)
            ]
        );
    }

    #[test]
    fn after_a_restart_every_place_is_from_the_last_time() {
        let places = [(id("x"), 0), (id("y"), 2)];
        assert_eq!(with_absent(&[], &places), places);
    }

    #[test]
    fn an_app_moved_since_is_where_it_is_now() {
        let places = [(id("x"), 0), (id("y"), 0)];
        let now = [(id("y"), 0), (id("x"), 1)];
        assert_eq!(with_absent(&now, &places), now);
    }

    #[test]
    fn a_place_follows_the_pin_before_it() {
        assert_eq!(moved_place(2, &["a", "b", "c"], &["b", "a", "c"]), 1);
        assert_eq!(moved_place(2, &["a", "b", "c"], &["a", "c"]), 1);
        assert_eq!(moved_place(1, &["a", "b"], &["b"]), 0);
        assert_eq!(moved_place(9, &["a"], &["n", "a"]), 2);
        assert_eq!(moved_place(0, &["a"], &["n", "a"]), 0);
    }

    #[test]
    fn closed_apps_leave_no_gap() {
        let previous = [(id("x"), 0), (id("y"), 0), (id("z"), 0)];
        let arranged = arrange(&[], &[(1, id("z")), (2, id("x"))], &previous);
        let order: Vec<AppKey> = arranged.others.into_iter().map(|other| other.key).collect();
        assert_eq!(order, vec![id("x"), id("z")]);
    }
}
