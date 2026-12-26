use std::collections::VecDeque;

/// Bounded undo stack that forgets the oldest entry once full, with a redo stack beside it.
///
/// Entries are whatever the app needs to step back: a snapshot or an inverse operation.
/// [`undo`](Self::undo) and [`redo`](Self::redo) swap the caller's current state for the
/// stored one, so the two stacks together never hold more than `capacity` entries.
pub struct UndoHistory<T> {
    entries: VecDeque<T>,
    redo_entries: Vec<T>,
    capacity: usize,
}

impl<T> UndoHistory<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            redo_entries: Vec::new(),
            capacity,
        }
    }

    /// Records the state before a new change, which invalidates everything that could be redone.
    pub fn remember(&mut self, entry: T) {
        self.redo_entries.clear();
        self.push(entry);
    }

    pub fn latest(&self) -> Option<&T> {
        self.entries.back()
    }

    pub fn discard_latest(&mut self) -> Option<T> {
        self.entries.pop_back()
    }

    /// Takes the latest undo entry and keeps `current` so the change can be redone.
    ///
    /// Returns `None`, dropping `current`, when there is nothing to undo. To apply the entry
    /// before committing, peek with [`latest`](Self::latest) first and call this on success.
    pub fn undo(&mut self, current: T) -> Option<T> {
        let entry = self.entries.pop_back()?;
        self.redo_entries.push(current);
        Some(entry)
    }

    /// Takes the latest redo entry and keeps `current` so the change can be undone again.
    ///
    /// Returns `None`, dropping `current`, when there is nothing to redo. To apply the entry
    /// before committing, peek with [`latest_redo`](Self::latest_redo) first.
    pub fn redo(&mut self, current: T) -> Option<T> {
        let entry = self.redo_entries.pop()?;
        self.push(current);
        Some(entry)
    }

    /// The entry the next [`redo`](Self::redo) would return.
    pub fn latest_redo(&self) -> Option<&T> {
        self.redo_entries.last()
    }

    /// Drops the latest redo entry without making it undoable.
    pub fn discard_latest_redo(&mut self) -> Option<T> {
        self.redo_entries.pop()
    }

    /// Forgets every undo and redo entry.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.redo_entries.clear();
    }

    /// Number of changes that can be undone.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there is nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of undone changes that can be redone.
    pub fn redo_len(&self) -> usize {
        self.redo_entries.len()
    }

    /// Whether [`redo`](Self::redo) would return an entry.
    pub fn can_redo(&self) -> bool {
        !self.redo_entries.is_empty()
    }

    fn push(&mut self, entry: T) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_most_recent_entries() {
        let mut history = UndoHistory::new(2);
        for entry in 1..=3 {
            history.remember(entry);
        }
        assert_eq!(history.discard_latest(), Some(3));
        assert_eq!(history.discard_latest(), Some(2));
        assert_eq!(history.discard_latest(), None);
    }

    #[test]
    fn zero_capacity_keeps_nothing() {
        let mut history = UndoHistory::new(0);
        history.remember(1);
        assert!(history.is_empty());
        assert_eq!(history.undo(2), None);
        assert!(!history.can_redo());
    }

    #[test]
    fn undo_and_redo_swap_the_current_state() {
        let mut history = UndoHistory::new(5);
        history.remember("a");
        history.remember("ab");

        assert_eq!(history.undo("abc"), Some("ab"));
        assert_eq!(history.undo("ab"), Some("a"));
        assert_eq!(history.undo("a"), None);
        assert_eq!((history.len(), history.redo_len()), (0, 2));

        assert_eq!(history.latest_redo(), Some(&"ab"));
        assert_eq!(history.redo("a"), Some("ab"));
        assert_eq!(history.redo("ab"), Some("abc"));
        assert_eq!(history.redo("abc"), None);
        assert_eq!((history.len(), history.redo_len()), (2, 0));
        assert_eq!(history.latest(), Some(&"ab"));
    }

    #[test]
    fn a_new_change_drops_the_redo_entries() {
        let mut history = UndoHistory::new(5);
        history.remember(1);
        assert_eq!(history.undo(2), Some(1));
        assert!(history.can_redo());

        history.remember(1);
        assert!(!history.can_redo());
        assert_eq!(history.redo(3), None);
        assert_eq!(history.len(), 1);
    }

    #[test]
    fn discarding_a_redo_entry_does_not_make_it_undoable() {
        let mut history = UndoHistory::new(5);
        history.remember(1);
        history.undo(2);

        assert_eq!(history.discard_latest_redo(), Some(2));
        assert!(history.is_empty());
        assert!(!history.can_redo());
    }

    #[test]
    fn clear_forgets_both_directions() {
        let mut history = UndoHistory::new(5);
        history.remember(1);
        history.remember(2);
        history.undo(3);

        history.clear();
        assert!(history.is_empty());
        assert!(!history.can_redo());
    }

    #[test]
    fn redo_respects_the_capacity() {
        let mut history = UndoHistory::new(1);
        history.remember(1);
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.redo(1), Some(2));
        assert_eq!((history.len(), history.redo_len()), (1, 0));
    }
}
