//! Browser-like back/forward history.

pub struct History<T> {
    items: Vec<T>,
    pos: usize,
}

impl<T: Clone> History<T> {
    pub fn new(first: T) -> Self {
        History { items: vec![first], pos: 0 }
    }
    pub fn current(&self) -> &T {
        &self.items[self.pos]
    }
    /// Visit a new screen: forward entries are dropped.
    pub fn push(&mut self, t: T) {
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
}
