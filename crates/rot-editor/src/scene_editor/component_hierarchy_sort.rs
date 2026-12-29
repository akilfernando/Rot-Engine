//! The Hierarchy's Name order (P5B-260): siblings A to Z under each parent.
//! Display only: the scene, its draw order and what scripts see keep the
//! scene order. Rows, ranges and keyboard steps follow what is shown;
//! commands that act on a selection read it in scene order.
use rot_scene::component_scene::ObjectNode;
use std::cmp::Ordering;

/// Compare names as a person reads them: ignoring case, with each run of
/// ASCII digits compared as a number, so `Crate 2` comes before `Crate 10`.
/// Letters compare by their Unicode lowercase code points, the same on every
/// platform and in every locale. Equal names (and `01` against `1`) return
/// `Equal`; callers break the tie by scene order.
pub(super) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut i, mut j) = (0, 0);
    let (x, y) = (a.as_bytes(), b.as_bytes());
    loop {
        match (x.get(i), y.get(j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let (m, n) = (digit_run(x, i), digit_run(y, j));
                let order = compare_numbers(&x[i..m], &y[j..n]);
                if order != Ordering::Equal {
                    return order;
                }
                (i, j) = (m, n);
            }
            (Some(p), Some(q)) if p.is_ascii() && q.is_ascii() => {
                let order = p.to_ascii_lowercase().cmp(&q.to_ascii_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                (i, j) = (i + 1, j + 1);
            }
            _ => {
                // Both indices sit on character boundaries: digits and other
                // ASCII bytes are whole characters.
                let p = a[i..].chars().next().unwrap_or_default();
                let q = b[j..].chars().next().unwrap_or_default();
                let order = p.to_lowercase().cmp(q.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                (i, j) = (i + p.len_utf8(), j + q.len_utf8());
            }
        }
    }
}

/// The end of the run of ASCII digits starting at `start`.
fn digit_run(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .map_or(bytes.len(), |length| start + length)
}

/// Compare two runs of digits by value, without parsing, so a run longer
/// than any integer type still compares.
fn compare_numbers(x: &[u8], y: &[u8]) -> Ordering {
    let trim = |run: &[u8]| -> usize { run.iter().take_while(|&&byte| byte == b'0').count() };
    let (x, y) = (&x[trim(x)..], &y[trim(y)..]);
    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
}

/// The Hierarchy rows in Name order, and where each object lands in it.
pub(super) struct NameOrder {
    /// The scene revision the order was built at.
    pub(super) revision: u64,
    /// Full rows (indices into the scene-order rows) in display order.
    pub(super) rows: Vec<usize>,
    /// Each object's position in `rows`, by scene index.
    pub(super) rank: Vec<u32>,
}

impl NameOrder {
    /// `rows` are the scene-order rows: (object index, depth), parents
    /// before children. Siblings are sorted by name, ties kept in scene order.
    pub(super) fn build(
        revision: u64,
        objects: &[ObjectNode],
        rows: &[(usize, usize)],
        parents: &[Option<usize>],
    ) -> Self {
        let mut full_row = vec![0; objects.len()];
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); objects.len()];
        let mut roots = Vec::new();
        for (row, &(index, _)) in rows.iter().enumerate() {
            full_row[index] = row;
            match parents[index] {
                Some(parent) => children[parent].push(index),
                None => roots.push(index),
            }
        }
        // A stable sort keeps scene order among equal names.
        let by_name = |a: &usize, b: &usize| natural_cmp(&objects[*a].name, &objects[*b].name);
        roots.sort_by(by_name);
        for list in &mut children {
            if list.len() > 1 {
                list.sort_by(by_name);
            }
        }
        let mut order = Vec::with_capacity(rows.len());
        let mut rank = vec![0; objects.len()];
        let mut stack: Vec<usize> = roots.into_iter().rev().collect();
        while let Some(index) = stack.pop() {
            rank[index] = order.len() as u32;
            order.push(full_row[index]);
            stack.extend(children[index].iter().rev());
        }
        Self {
            revision,
            rows: order,
            rank,
        }
    }
}

/// Sort `items` by the name `name` gives each, ties in their current order.
pub(super) fn sort_by_name<'a, T>(items: &mut [T], name: impl Fn(&T) -> &'a str) {
    items.sort_by(|a, b| natural_cmp(name(a), name(b)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_ignoring_case_with_numbers_as_numbers() {
        let mut names = vec![
            "crate 10", "Crate 2", "apple", "Crate 1", "Banana", "crate", "Crate 02", "Zed",
            "Élan", "x9", "x10", "X09b",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "apple", "Banana", "crate", "Crate 1", "Crate 2", "Crate 02", "crate 10", "x9",
                "X09b", "x10", "Zed", "Élan",
            ]
        );
        assert_eq!(natural_cmp("Light", "light"), Ordering::Equal);
        assert_eq!(
            natural_cmp("a99999999999999999999999", "a100000000000000000000000"),
            Ordering::Less
        );
    }
}
