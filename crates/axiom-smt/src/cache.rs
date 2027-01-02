//! One function, one declaration set, one solver session. Persisted files
//! are never evidence of a proof. Only record successful solver responses.
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Proofs<'a>(HashSet<(&'a [Arc<str>], &'a str)>);

impl<'a> Proofs<'a> {
    pub(super) fn contains(&self, assumptions: &'a [Arc<str>], goal: &'a str) -> bool {
        self.0.contains(&(assumptions, goal))
    }

    pub(super) fn record(&mut self, assumptions: &'a [Arc<str>], goal: &'a str) {
        self.0.insert((assumptions, goal));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_requires_same_scope_path_and_goal() {
        let path = [Arc::from("a"), Arc::from("b")];
        let reversed = [Arc::from("b"), Arc::from("a")];
        let mut proofs = Proofs::default();
        proofs.record(&path, "a");
        assert!(proofs.contains(&path, "a"));
        assert!(!proofs.contains(&path, "b"));
        assert!(!proofs.contains(&reversed, "a"));
        assert!(!proofs.contains(&[], "a"));
        assert!(!Proofs::default().contains(&path, "a"));
    }
}
