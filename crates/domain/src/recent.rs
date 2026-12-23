//! Things in the order they were last used.

/// The latest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent<T>(Vec<T>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Copy + PartialEq> Recent<T> {
    /// `item` is in use now. One that is not known is left out until [`Self::keep`] adds it.
    pub fn raise(&mut self, item: T) {
        if let Some(index) = self.0.iter().position(|&known| known == item) {
            self.0[..=index].rotate_right(1);
        }
    }

    /// Forgets what is not among `present`, and adds what is new after the rest, in the order
    /// given.
    pub fn keep(&mut self, present: &[T]) {
        self.0.retain(|item| present.contains(item));
        for item in present {
            if !self.0.contains(item) {
                self.0.push(*item);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = T> {
        self.0.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(recent: &Recent<u8>) -> Vec<u8> {
        recent.iter().collect()
    }

    #[test]
    fn the_last_used_comes_first() {
        let mut recent = Recent::default();
        recent.keep(&[1, 2, 3]);
        recent.raise(3);
        assert_eq!(order(&recent), [3, 1, 2]);
        recent.raise(1);
        assert_eq!(order(&recent), [1, 3, 2]);
        recent.raise(1);
        recent.raise(9);
        assert_eq!(order(&recent), [1, 3, 2]);
    }

    #[test]
    fn the_order_outlives_a_new_listing() {
        let mut recent = Recent::default();
        recent.keep(&[1, 2, 3]);
        recent.raise(3);
        recent.keep(&[4, 2, 3]);
        assert_eq!(order(&recent), [3, 2, 4]);
    }
}
