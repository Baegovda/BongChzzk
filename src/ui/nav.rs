//! Browser-like back/forward history.

pub struct History<T> {
    items: Vec<T>,
    pos: usize,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(first: T) -> Self {
        History { items: vec![first], pos: 0 }
    }
    pub fn current(&self) -> &T {
        &self.items[self.pos]
    }
    /// Visit a new screen: forward entries are dropped.
    /// Visiting the screen we are already on is a no-op (keeps the forward list), like a browser reload.
    pub fn push(&mut self, t: T) {
        if self.items[self.pos] == t {
            return;
        }
        self.items.truncate(self.pos + 1);
        self.items.push(t);
        self.pos = self.items.len() - 1;
        if self.items.len() > 100 {
            self.items.remove(0);
            self.pos -= 1;
        }
    }
    pub fn can_back(&self) -> bool {
        self.pos > 0
    }
    pub fn can_forward(&self) -> bool {
        self.pos + 1 < self.items.len()
    }
    pub fn back(&mut self) -> Option<T> {
        if self.can_back() {
            self.pos -= 1;
            Some(self.items[self.pos].clone())
        } else {
            None
        }
    }
    pub fn forward(&mut self) -> Option<T> {
        if self.can_forward() {
            self.pos += 1;
            Some(self.items[self.pos].clone())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_forward_and_truncate() {
        let mut h = History::new("home");
        h.push("live");
        h.push("watch");
        assert!(h.can_back() && !h.can_forward());
        assert_eq!(h.back(), Some("live"));
        assert_eq!(h.back(), Some("home"));
        assert_eq!(h.back(), None);
        assert_eq!(h.forward(), Some("live"));
        assert_eq!(h.forward(), Some("watch"));
        assert_eq!(h.forward(), None);
        h.back();
        h.push("cats");
        assert!(!h.can_forward());
        assert_eq!(*h.current(), "cats");
        assert_eq!(h.back(), Some("live"));
    }

    /// Home -> Watch -> Back -> Forward -> Back must end on Home, never on a screen
    /// that was only visited later (settings), even when the same screen is re-opened
    /// while already on it (double click, live-start toast for the open channel).
    #[test]
    fn watch_back_forward_back_never_lands_on_settings() {
        let mut h = History::new("home");
        h.push("watch:a");
        h.push("watch:a"); // duplicate open of the channel we are on
        assert_eq!(h.back(), Some("home"));
        assert_eq!(h.forward(), Some("watch:a"));
        assert_eq!(h.back(), Some("home"));
        assert_eq!(h.back(), None);
        // settings opened from Home drops the forward entry, as in a browser
        h.push("settings");
        assert!(!h.can_forward());
        assert_eq!(h.back(), Some("home"));
        assert_eq!(h.forward(), Some("settings"));
        // watch -> settings -> back -> forward -> back lands on watch
        let mut h = History::new("home");
        h.push("watch:a");
        h.push("settings");
        assert_eq!(h.back(), Some("watch:a"));
        assert_eq!(h.forward(), Some("settings"));
        assert_eq!(h.back(), Some("watch:a"));
        assert_eq!(*h.current(), "watch:a");
    }
}
