//! Next and Previous through the whole library: the order they walk, and the
//! one beside the one shown.

use std::collections::{HashMap, HashSet};

use super::library::{Entry, norm};

/// The keys by name, then folder, as the picker sorts its cards.
pub fn by_name<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<String> {
    let mut all: Vec<&Entry> = entries.into_iter().collect();
    all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.folder.to_lowercase(), norm(&e.key)));
    all.into_iter().map(|e| e.key.clone()).collect()
}

/// The nearest of `can` after `from` in `order` (before it, with `step`
/// below 0), going round at either end; from the start (or the end) when
/// `from` has no place there. Those not in `can` are passed over, so one
/// hidden or not to be shown now still has its place to go on from. The
/// only one comes back as itself.
pub fn beside(order: &[String], can: &[String], from: Option<&str>, step: i32) -> Option<String> {
    let can: HashSet<String> = can.iter().map(|k| norm(k)).collect();
    let places: HashMap<String, usize> = order.iter().enumerate().rev().map(|(i, k)| (norm(k), i)).collect();
    let n = order.len() as i64;
    let by = if step < 0 { -1 } else { 1 };
    let start = from.and_then(|f| places.get(&norm(f))).map_or(if by > 0 { -1 } else { n }, |i| *i as i64);
    (1..=n).map(|k| (start + by * k).rem_euclid(n) as usize).find(|i| can.contains(&norm(&order[*i]))).map(|i| order[i].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::everyday::library::Kind;

    fn list(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn previous_undoes_next_all_the_way_round() {
        let all = list("a b c d");
        let mut at = "a".to_string();
        let mut seen = vec![at.clone()];
        for _ in 0..4 {
            at = beside(&all, &all, Some(&at), 1).unwrap();
            seen.push(at.clone());
        }
        assert_eq!(seen, list("a b c d a"));
        for want in ["d", "c", "b", "a"] {
            at = beside(&all, &all, Some(&at), -1).unwrap();
            assert_eq!(at, want);
        }
    }

    #[test]
    fn those_that_cant_be_shown_are_passed_over_and_keep_their_place() {
        let (all, can) = (list("a we:1 b we:2 c"), list("a b c"));
        assert_eq!(beside(&all, &can, Some("we:2"), 1).as_deref(), Some("c"), "from one that can't be shown any more");
        assert_eq!(beside(&all, &can, Some("WE:2"), -1).as_deref(), Some("b"));
        assert_eq!(beside(&all, &can, Some("a"), 1).as_deref(), Some("b"));
        assert_eq!(beside(&all, &can, None, 1).as_deref(), Some("a"));
        assert_eq!(beside(&all, &can, Some("elsewhere"), -1).as_deref(), Some("c"));
        assert_eq!(beside(&all, &list("b"), Some("b"), 1).as_deref(), Some("b"), "the only one");
        assert_eq!(beside(&all, &[], Some("a"), 1), None);
        assert_eq!(beside(&[], &can, None, 1), None);
    }

    #[test]
    fn by_name_whatever_the_folder_or_kind() {
        let e = |key: &str, name: &str, kind| Entry { key: key.into(), name: name.into(), folder: "f".into(), kind, tags: Vec::new(), colour: None, modified: 0, thumb: None };
        let lib = [e("D:\\z\\apple.jpg", "apple", Kind::Still), e("we:9", "Banana", Kind::Engine), e("C:\\a\\cherry.mp4", "cherry", Kind::Video)];
        assert_eq!(by_name(lib.iter().rev()), ["D:\\z\\apple.jpg", "we:9", "C:\\a\\cherry.mp4"]);
    }
}
