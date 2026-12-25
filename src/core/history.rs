use std::time::{Duration, Instant};

const MAX_UNDO_STEPS: usize = 120;
const COALESCE_WINDOW: Duration = Duration::from_millis(550);

/// Persistent undo/redo history for the script text.
/// Survives switching between editor and prompter modes, file loads, and clears.
pub struct TextHistory {
    current: String,
    undo_stack: Vec<String>,
    redo_stack: Vec<String>,
    revision: u64,
    cached_words: usize,
    last_edit: Option<Instant>,
    last_len: usize,
}

impl TextHistory {
    pub fn new(initial: String) -> Self {
        let cached_words = count_words(&initial);
        let last_len = initial.len();
        Self {
            current: initial,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            revision: 1,
            cached_words,
            last_edit: None,
            last_len,
        }
    }

    pub fn text(&self) -> &str {
        &self.current
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn word_count(&self) -> usize {
        self.cached_words
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Commits a new text state. Rapid single-character edits within `COALESCE_WINDOW`
    /// are grouped into one undo step unless `force_checkpoint` is true or a newline/paste occurred.
    pub fn commit(&mut self, next: String, now: Instant, force_checkpoint: bool) -> bool {
        if next == self.current {
            return false;
        }

        let len_diff = next.len().abs_diff(self.last_len);
        let added_newline = next.ends_with('\n') && !self.current.ends_with('\n');
        let within_window = self
            .last_edit
            .map(|t| now.duration_since(t) <= COALESCE_WINDOW)
            .unwrap_or(false);

        let should_push = force_checkpoint
            || self.undo_stack.is_empty()
            || !within_window
            || len_diff > 12
            || added_newline;

        if should_push {
            self.undo_stack
                .push(std::mem::replace(&mut self.current, next));
            if self.undo_stack.len() > MAX_UNDO_STEPS {
                self.undo_stack.remove(0);
            }
        } else {
            self.current = next;
        }

        self.redo_stack.clear();
        self.last_edit = if force_checkpoint { None } else { Some(now) };
        self.last_len = self.current.len();
        self.cached_words = count_words(&self.current);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, prev);
        self.redo_stack.push(cur);
        self.last_edit = None;
        self.last_len = self.current.len();
        self.cached_words = count_words(&self.current);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.current, next);
        self.undo_stack.push(cur);
        self.last_edit = None;
        self.last_len = self.current.len();
        self.cached_words = count_words(&self.current);
        self.revision = self.revision.wrapping_add(1);
        true
    }
}

fn count_words(s: &str) -> usize {
    s.split_whitespace().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip_and_coalescing() {
        let t0 = Instant::now();
        let mut hist = TextHistory::new("Halo".to_string());
        assert!(!hist.can_undo());
        assert_eq!(hist.word_count(), 1);

        // Rapid typing coalesces into one undo step
        hist.commit("Halo ".to_string(), t0, false);
        hist.commit("Halo d".to_string(), t0 + Duration::from_millis(80), false);
        hist.commit(
            "Halo dunia".to_string(),
            t0 + Duration::from_millis(160),
            false,
        );
        assert_eq!(hist.text(), "Halo dunia");
        assert_eq!(hist.word_count(), 2);

        // Force checkpoint (e.g. clear or load) creates a separate step
        hist.commit(String::new(), t0 + Duration::from_millis(200), true);
        assert_eq!(hist.text(), "");

        assert!(hist.undo());
        assert_eq!(hist.text(), "Halo dunia");
        assert!(hist.undo());
        assert_eq!(hist.text(), "Halo");
        assert!(!hist.undo());

        assert!(hist.redo());
        assert_eq!(hist.text(), "Halo dunia");
        assert!(hist.redo());
        assert_eq!(hist.text(), "");
        assert!(!hist.redo());
    }

    #[test]
    fn new_edit_clears_redo_branch() {
        let t0 = Instant::now();
        let mut hist = TextHistory::new("A".to_string());
        hist.commit("B".to_string(), t0, true);
        hist.commit("C".to_string(), t0 + Duration::from_secs(1), true);
        assert!(hist.undo());
        assert!(hist.can_redo());

        hist.commit("D".to_string(), t0 + Duration::from_secs(2), true);
        assert!(!hist.can_redo());
        assert_eq!(hist.text(), "D");
    }
}
