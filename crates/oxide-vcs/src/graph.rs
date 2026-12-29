//! The log's commit graph (D-155): a lane per line of history, as IntelliJ
//! draws it. Commits come newest first; each row says which lane its
//! commit is in and which lines cross the row: in its upper half (from
//! the row above down to the commit, or straight through) and its lower
//! half (from the commit down to its parents' lanes, or straight
//! through). Lanes keep their place (a freed lane is reused later), so
//! lines that pass through stay straight.

use crate::Commit;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphRow {
    /// The commit's lane.
    pub lane: usize,
    /// Lines in the upper half: (lane at the top, lane at the middle).
    pub upper: Vec<(usize, usize)>,
    /// Lines in the lower half: (lane at the middle, lane at the bottom).
    pub lower: Vec<(usize, usize)>,
    /// Lanes in use across the row (for its width).
    pub width: usize,
}

pub fn graph(commits: &[Commit]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<&str>> = Vec::new();
    let mut rows = Vec::with_capacity(commits.len());
    for c in commits {
        let id = c.id.as_str();
        let before = lanes.clone();
        let free = |lanes: &Vec<Option<&str>>| lanes.iter().position(Option::is_none);
        let lane = match lanes.iter().position(|l| *l == Some(id)) {
            Some(i) => i,
            None => match free(&lanes) {
                Some(i) => i,
                None => {
                    lanes.push(None);
                    lanes.len() - 1
                }
            },
        };
        // Other lines that were heading for this commit end here (the
        // branches it merges, seen from below).
        let mut upper = Vec::new();
        for (i, l) in before.iter().enumerate() {
            match l {
                Some(x) if *x == id => upper.push((i, lane)),
                Some(_) => upper.push((i, i)),
                None => {}
            }
        }
        for l in lanes.iter_mut() {
            if *l == Some(id) {
                *l = None;
            }
        }
        // The commit's lane continues to its first parent; other parents
        // get a lane each unless one is already waiting for them.
        let mut lower = Vec::new();
        for (n, p) in c.parents.iter().enumerate() {
            let p = p.as_str();
            let waiting = lanes.iter().position(|l| *l == Some(p));
            let to = if let Some(j) = waiting
                && n == 0
                && lane < j
            {
                // The first parent is waiting further right: its line
                // bends into this lane, so history stays on the left.
                lanes[j] = None;
                lanes[lane] = Some(p);
                lower.push((j, lane));
                lane
            } else if let Some(j) = waiting {
                j
            } else if n == 0 {
                lanes[lane] = Some(p);
                lane
            } else {
                match free(&lanes) {
                    Some(j) if j != lane => {
                        lanes[j] = Some(p);
                        j
                    }
                    _ => {
                        lanes.push(Some(p));
                        lanes.len() - 1
                    }
                }
            };
            lower.push((lane, to));
        }
        for (i, l) in lanes.iter().enumerate() {
            if l.is_some() && i != lane && before.get(i).is_some_and(|b| b == l) {
                lower.push((i, i));
            }
        }
        while lanes.last() == Some(&None) {
            lanes.pop();
        }
        let width = before.len().max(lanes.len()).max(lane + 1);
        rows.push(GraphRow {
            lane,
            upper,
            lower,
            width,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str, parents: &[&str]) -> Commit {
        Commit {
            id: id.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: String::new(),
            email: String::new(),
            time: 0,
            offset: 0,
            summary: String::new(),
            change: None,
            message: String::new(),
        }
    }

    #[test]
    fn a_line_of_history_is_one_lane() {
        let g = graph(&[c("c", &["b"]), c("b", &["a"]), c("a", &[])]);
        assert!(g.iter().all(|r| r.lane == 0 && r.width == 1));
        assert_eq!(g[0].upper, []);
        assert_eq!(g[1].upper, [(0, 0)]);
        assert_eq!(g[2].lower, []);
    }

    #[test]
    fn a_merge_branches_and_joins() {
        // m merges f into b; f and b both come from a.
        let g = graph(&[
            c("m", &["b", "f"]),
            c("f", &["a"]),
            c("b", &["a"]),
            c("a", &[]),
        ]);
        assert_eq!(g[0].lower, [(0, 0), (0, 1)], "to both parents");
        assert_eq!(g[1].lane, 1, "the branch in its own lane");
        assert_eq!(g[1].lower, [(1, 1), (0, 0)], "b's line passes it");
        assert_eq!(g[2].lane, 0);
        assert_eq!(g[2].lower, [(1, 0), (0, 0)], "f's line bends back in");
        // a: one line arrives, on the left.
        assert_eq!(g[3].lane, 0);
        assert_eq!(g[3].upper, [(0, 0)]);
    }
}
