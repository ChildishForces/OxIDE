//! What the log will look like once changes are moved: the part of its
//! graph around them, drawn beside the choices that decide it, each commit
//! sliding to its new place as they change.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::widgets::{elide, ui_style};
use oxide_ui::kit::{AccessCx, DrawCx, Widget};
use oxide_ui::theme::{self, motion};
use oxide_vcs::{Commit, Moved, Place};

use crate::vcs_cards::title;

/// A commit of the preview, the newest first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spot {
    pub id: String,
    pub title: String,
    pub moved: bool,
    /// Its line: 0, or 1 for one that starts there.
    pub lane: usize,
    /// The spots it's on, by their place in the list, and whether it's on
    /// something that isn't shown.
    pub on: Vec<usize>,
    pub more: bool,
}

/// The most of the moved changes drawn.
const MOVED: usize = 3;

/// Those of `commits` that are before `ids`, themselves too.
fn before(parents: &HashMap<&str, Vec<&str>>, ids: Vec<&str>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut left = ids;
    while let Some(id) = left.pop() {
        if seen.insert(id.to_string()) {
            left.extend(parents.get(id).into_iter().flatten());
        }
    }
    seen
}

/// Why changes can't go to a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// What they'd go on goes with them, or isn't loaded.
    Along,
    /// A change that can't be rewritten would move.
    MovesFixed,
    /// One would have to go on top of them.
    UnderFixed,
}

fn fixed(c: &Commit) -> bool {
    c.change.as_ref().is_some_and(|c| c.fixed)
}

/// Whether what would go on top of what's put at `place` can't be
/// rewritten: that change itself, or one of those on it.
pub(crate) fn under_fixed(commits: &[Commit], place: &Place) -> bool {
    commits.iter().any(|c| {
        let rewritten = match place {
            Place::On(_) => false,
            Place::After(at) => c.parents.contains(at),
            Place::Before(at) => c.id == *at,
        };
        rewritten && fixed(c)
    })
}

/// The graph around `ids` once they're moved to `place`, if they can be.
pub(crate) fn after(
    commits: &[Commit],
    ids: &[String],
    moved: Moved,
    place: &Place,
) -> Result<Vec<Spot>, Refused> {
    let at = place.at();
    let old: HashMap<&str, Vec<&str>> = commits
        .iter()
        .map(|c| {
            let on = c.parents.iter().map(String::as_str).collect();
            (c.id.as_str(), on)
        })
        .collect();
    // What's moved.
    let mut going: HashSet<String> = ids.iter().cloned().collect();
    if moved == Moved::Line {
        let there = before(&old, vec![at]);
        let mine = before(&old, ids.iter().map(String::as_str).collect());
        going.extend(mine.into_iter().filter(|id| !there.contains(id)));
    }
    if moved != Moved::Alone {
        // The log has a commit after everything that's on it.
        for c in commits.iter().rev() {
            if c.parents.iter().any(|p| going.contains(p)) {
                going.insert(c.id.clone());
            }
        }
    }
    if going.contains(at) || !old.contains_key(at) {
        return Err(Refused::Along);
    }
    if commits.iter().any(|c| going.contains(&c.id) && fixed(c)) {
        return Err(Refused::MovesFixed);
    }
    if under_fixed(commits, place) {
        return Err(Refused::UnderFixed);
    }
    // What stays goes on what the moved ones were on.
    let stays_on = |id: &str| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut left: Vec<&str> = old.get(id).cloned().unwrap_or_default();
        left.reverse();
        while let Some(p) = left.pop() {
            if going.contains(p) {
                left.extend(old.get(p).into_iter().flatten().rev());
            } else if !out.iter().any(|o| o == p) {
                out.push(p.to_string());
            }
        }
        out
    };
    let moves = commits.iter().filter(|c| going.contains(&c.id));
    let under_moved: HashSet<&str> = moves.flat_map(|c| &c.parents).map(String::as_str).collect();
    let shown_moved: Vec<&Commit> = commits.iter().filter(|c| going.contains(&c.id)).collect();
    let heads = shown_moved
        .iter()
        .filter(|c| !under_moved.contains(c.id.as_str()));
    let heads: Vec<String> = heads.map(|c| c.id.clone()).collect();
    let base = match place {
        Place::Before(_) => stays_on(at),
        _ => vec![at.to_string()],
    };
    let new_on = |c: &Commit| -> Vec<String> {
        if going.contains(&c.id) {
            let within = c.parents.iter().filter(|p| going.contains(*p));
            let within: Vec<String> = within.cloned().collect();
            return if within.is_empty() {
                base.clone()
            } else {
                within
            };
        }
        match place {
            Place::Before(_) if c.id == at => heads.clone(),
            Place::After(_) => {
                let on = stays_on(&c.id).into_iter();
                on.flat_map(|p| if p == at { heads.clone() } else { vec![p] })
                    .collect()
            }
            _ => stays_on(&c.id),
        }
    };
    // One that's on the destination, the moved, the destination, and one
    // under it all.
    let stay = || {
        commits
            .iter()
            .filter(|c| !going.contains(&c.id) && c.id != at)
    };
    let top: Vec<&str> = match place {
        Place::After(_) => heads.iter().map(String::as_str).collect(),
        _ => vec![at],
    };
    let above = stay().find(|c| new_on(c).iter().any(|p| top.contains(&p.as_str())));
    let find = |id: &str| commits.iter().find(|c| c.id == id);
    let dest = find(at).into_iter();
    let few = shown_moved.iter().copied().take(MOVED);
    let mut order: Vec<&Commit> = above.into_iter().collect();
    match place {
        Place::Before(_) => order.extend(dest.chain(few)),
        _ => order.extend(few.chain(dest)),
    }
    let last = order.last().map(|c| new_on(c)).unwrap_or_default();
    let under = match place {
        Place::Before(_) => base.first().cloned(),
        _ => last.first().cloned(),
    };
    order.extend(under.as_deref().and_then(find));
    let aside = matches!(place, Place::On(_)) && above.is_some();
    let place_of = |id: &String| order.iter().position(|c| c.id == *id);
    let hidden = shown_moved.len().saturating_sub(MOVED);
    let spots = order
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mine = going.contains(&c.id);
            let on = new_on(c);
            let mut spots: Vec<usize> = on.iter().filter_map(place_of).filter(|p| *p > i).collect();
            // The last one drawn stands for those that aren't.
            let last = mine && order.get(i + 1).is_none_or(|n| !going.contains(&n.id));
            if last && hidden > 0 {
                spots = base
                    .iter()
                    .filter_map(place_of)
                    .filter(|p| *p > i)
                    .collect();
            }
            let name = match last && hidden > 0 {
                true => format!("{} and {hidden} more", title(c)),
                false => title(c),
            };
            Spot {
                id: c.id.clone(),
                title: name,
                moved: mine,
                lane: usize::from(mine && aside),
                more: spots.is_empty() && !on.is_empty(),
                on: spots,
            }
        })
        .collect();
    Ok(spots)
}

const ROW: f32 = 34.0;
const LANE: f32 = 18.0;
const LEFT: f32 = 16.0;
const DOT: f32 = 10.0;

/// The preview: give it the spots with [`set`](Self::set).
pub(crate) struct PlacePreview {
    spots: Vec<Spot>,
    /// Where each was when they last changed, and when that was.
    from: HashMap<String, (f32, f32)>,
    since: Option<Instant>,
}

impl PlacePreview {
    pub fn new(spots: Vec<Spot>) -> Self {
        Self {
            spots,
            from: HashMap::new(),
            since: None,
        }
    }

    pub fn spots(&self) -> &[Spot] {
        &self.spots
    }

    /// Show these. Through `tree.get_mut`, which repaints it.
    pub fn set(&mut self, spots: Vec<Spot>) {
        let t = self.progress();
        let was = self.spots.iter().enumerate();
        self.from = was.map(|(i, s)| (s.id.clone(), self.at(i, s, t))).collect();
        self.spots = spots;
        self.since = Some(Instant::now());
    }

    /// How far they've slid.
    fn progress(&self) -> f32 {
        let Some(since) = self.since.filter(|_| !motion::instant()) else {
            return 1.0;
        };
        let t = since.elapsed().as_secs_f32() / motion::PROGRESS.as_secs_f32();
        motion::EASE_TRAVEL.at(t.min(1.0))
    }

    /// Where a spot is, in lanes and rows.
    fn at(&self, i: usize, spot: &Spot, t: f32) -> (f32, f32) {
        let to = (spot.lane as f32, i as f32);
        let from = self.from.get(&spot.id).copied().unwrap_or(to);
        (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
    }
}

/// How many rows it's given room for.
pub(crate) const ROWS: f32 = 6.0;

impl Widget for PlacePreview {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(ROWS * ROW),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let (b, s) = (cx.bounds(), cx.scale);
        let snap = |v: f32| (v * s).round() / s;
        if self.spots.is_empty() {
            let text = "Can't go there";
            let (quiet, style) = (theme::UI_TEXT_MUTED.get(), ui_style(12.0));
            let line = cx.text.shape_line(text, &[], quiet, &style, s);
            let left = snap(b.x + (b.w - line.width / s) / 2.0);
            let at = (left, snap(b.y + (b.h - line.height / s) / 2.0));
            cx.text.paint_line(cx.scene, &line, at);
            return;
        }
        let t = self.progress();
        let top = b.y + ((ROWS - self.spots.len() as f32) * ROW / 2.0).max(0.0);
        let center = |(lane, row): (f32, f32)| {
            let x = b.x + LEFT + lane * LANE;
            (snap(x), snap(top + (row + 0.5) * ROW))
        };
        let at = self.spots.iter().enumerate();
        let at: Vec<(f32, f32)> = at.map(|(i, spot)| center(self.at(i, spot, t))).collect();
        let color = |spot: &Spot| match spot.moved {
            true => theme::ACCENT.get(),
            false => theme::UI_TEXT_FAINT.get(),
        };
        let widest = self.spots.iter().map(|s| s.lane).max().unwrap_or(0) as f32;
        cx.scene.push_clip(b);
        for (spot, (x, y)) in self.spots.iter().zip(&at) {
            for on in &spot.on {
                bend(cx, (*x, *y), at[*on], color(spot));
            }
            if spot.more {
                let end = (*x, y + ROW * 0.5);
                bend(cx, (*x, *y), end, color(spot));
            }
        }
        let text_x = b.x + LEFT + widest * LANE + 16.0;
        for (spot, (x, y)) in self.spots.iter().zip(&at) {
            if spot.moved {
                let mut fill = theme::ACCENT.get();
                fill.a *= 0.16;
                let r = Rect::new(text_x - 8.0, y - 13.0, b.x + b.w - text_x, 26.0);
                cx.scene.quad(Quad::fill(r, fill).rounded(6.0));
            }
            let dot = Rect::new(x - DOT / 2.0, y - DOT / 2.0, DOT, DOT);
            cx.scene
                .quad(Quad::fill(dot, color(spot)).rounded(DOT / 2.0));
            let ink = match spot.moved {
                true => theme::UI_TEXT.get(),
                false => theme::UI_TEXT_SECONDARY.get(),
            };
            let style = ui_style(12.0);
            let room = b.x + b.w - text_x - 14.0;
            let line = cx.text.shape_line(&spot.title, &[], ink, &style, s);
            let line = match line.width / s > room {
                true => elide(cx.text, &spot.title, room, ink, false, &style, s),
                false => line,
            };
            let at = (text_x, snap(y - line.height / s / 2.0));
            cx.text.paint_line(cx.scene, &line, at);
        }
        cx.scene.pop_clip();
        if t < 1.0 {
            cx.set_needs_display_in_at(b, Instant::now() + motion::FRAME);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_label("The log after this, newest first");
        let said = self.spots.iter().map(|s| match s.moved {
            true => format!("{} (moved)", s.title),
            false => s.title.clone(),
        });
        cx.node.set_value(said.collect::<Vec<_>>().join(", "));
    }

    oxide_ui::impl_as_any!();
}

/// A line from one commit down to another: straight, or down its own lane
/// and across just above the other.
fn bend(cx: &mut DrawCx, (x0, y0): (f32, f32), (x1, y1): (f32, f32), color: Color) {
    let across = (x1 - x0).abs();
    let turn = (y1 - y0 - ROW * 0.7).max(0.0);
    if across < 0.5 {
        let r = Rect::new(x0 - 1.0, y0.min(y1), 2.0, (y1 - y0).abs());
        return cx.scene.quad(Quad::fill(r, color));
    }
    let down = Rect::new(x0 - 1.0, y0, 2.0, turn);
    cx.scene.quad(Quad::fill(down, color));
    let (from, span) = (y0 + turn, y1 - y0 - turn);
    let steps = (span.abs().max(across) * 2.0).ceil().max(1.0) as usize;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        // Eased across, so it leaves and arrives straight.
        let e = t * t * (3.0 - 2.0 * t);
        let (x, y) = (x0 + (x1 - x0) * e, from + span * t);
        let dot = Rect::new(x - 1.0, y - 1.0, 2.0, 2.0);
        cx.scene.quad(Quad::fill(dot, color).rounded(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// e on d on c on b on a, and x on b.
    fn log() -> Vec<Commit> {
        let of = [
            ("e", "d"),
            ("x", "b"),
            ("d", "c"),
            ("c", "b"),
            ("b", "a"),
            ("a", ""),
        ];
        let commit = |(id, on): (&str, &str)| Commit {
            id: id.into(),
            summary: id.to_uppercase(),
            parents: (!on.is_empty())
                .then(|| on.to_string())
                .into_iter()
                .collect(),
            ..Default::default()
        };
        of.into_iter().map(commit).collect()
    }

    /// "D1*>x": the title, its lane, whether it's moved, what it's on.
    fn drawn(ids: &[&str], moved: Moved, place: Place) -> Vec<String> {
        let ids: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        let spots = after(&log(), &ids, moved, &place).unwrap();
        let say = |s: &Spot| {
            let on: Vec<&str> = s.on.iter().map(|i| spots[*i].id.as_str()).collect();
            let star = if s.moved { "*" } else { "" };
            let more = if s.more { "+" } else { "" };
            format!("{}{}{star}>{}{more}", s.title, s.lane, on.join(","))
        };
        spots.iter().map(say).collect()
    }

    #[test]
    fn what_a_move_leads_to() {
        let at = |id: &str| id.to_string();
        // Alone, onto one with nothing on it.
        assert_eq!(
            drawn(&["d"], Moved::Alone, Place::On(at("x"))),
            ["D0*>x", "X0>b", "B0>+"]
        );
        // Onto one that has something on it already: a line of its own.
        assert_eq!(
            drawn(&["d"], Moved::Alone, Place::On(at("b"))),
            ["X0>b", "D1*>b", "B0>a", "A0>"]
        );
        // With what's after it.
        assert_eq!(
            drawn(&["d"], Moved::WithLater, Place::On(at("x"))),
            ["E0*>d", "D0*>x", "X0>b", "B0>+"]
        );
        // All the destination hasn't.
        assert_eq!(
            drawn(&["d"], Moved::Line, Place::On(at("x"))),
            ["E0*>d", "D0*>c", "C0*>x", "X0>b", "B0>+"]
        );
        // Between two.
        assert_eq!(
            drawn(&["x"], Moved::Alone, Place::After(at("c"))),
            ["D0>x", "X0*>c", "C0>b", "B0>+"]
        );
        assert_eq!(
            drawn(&["x"], Moved::Alone, Place::Before(at("c"))),
            ["D0>c", "C0>x", "X0*>b", "B0>+"]
        );
        // Swapped with the one after it, which closes the gap.
        assert_eq!(
            drawn(&["c"], Moved::Alone, Place::After(at("d"))),
            ["E0>c", "C0*>d", "D0>b", "B0>+"]
        );
        // Onto what goes along.
        let no = |moved, to: &str| after(&log(), &[at("c")], moved, &Place::On(at(to)));
        assert_eq!(no(Moved::WithLater, "e"), Err(Refused::Along));
        assert_eq!(no(Moved::Alone, "gone"), Err(Refused::Along));
    }

    /// What can't be rewritten neither moves nor goes on what's moved.
    #[test]
    fn what_is_fixed_stays() {
        let mut log = log();
        for c in log.iter_mut().filter(|c| ["c", "b", "a"].contains(&&*c.id)) {
            c.change = Some(oxide_vcs::LogChange {
                fixed: true,
                ..Default::default()
            });
        }
        let to = |id: &str, moved, place: fn(String) -> Place, at: &str| {
            after(&log, &[id.to_string()], moved, &place(at.into())).map(|_| ())
        };
        // D's line, onto x: c would come along.
        assert_eq!(
            to("d", Moved::Line, Place::On, "x"),
            Err(Refused::MovesFixed)
        );
        assert_eq!(to("d", Moved::WithLater, Place::On, "x"), Ok(()));
        // C is on b.
        for (place, at) in [
            (Place::After as fn(String) -> Place, "b"),
            (Place::Before, "c"),
        ] {
            assert_eq!(to("x", Moved::Alone, place, at), Err(Refused::UnderFixed));
        }
        // Only what can be rewritten is on c.
        assert_eq!(to("x", Moved::Alone, Place::After, "c"), Ok(()));
        assert_eq!(to("x", Moved::Alone, Place::On, "b"), Ok(()));
    }

    /// All the log loaded moving at once: worked out on the UI thread.
    #[test]
    fn a_long_log_is_quick() {
        let commit = |i: usize| Commit {
            id: format!("{i:040}"),
            parents: vec![format!("{:040}", i + 1)],
            ..Default::default()
        };
        let log: Vec<Commit> = (0..2000).map(commit).collect();
        let (ids, at) = ([log[1990].id.clone()], log[1995].id.clone());
        let start = Instant::now();
        let spots = after(&log, &ids, Moved::WithLater, &Place::On(at)).unwrap();
        let took = start.elapsed();
        assert!(spots.iter().any(|s| s.title.contains("1988 more")));
        println!("2,000 commits: {took:?}");
        assert!(took.as_millis() < 500, "{took:?}");
    }

    #[test]
    fn a_long_line_is_cut_short() {
        let ids = ["e", "d", "c", "b"];
        assert_eq!(
            drawn(&ids, Moved::Alone, Place::On("a".into())),
            ["X0>a", "E1*>d", "D1*>c", "C and 1 more1*>a", "A0>"]
        );
    }
}
