//! What the version control dialogs show things as (the kit's cards): a
//! commit with its branches and who made it, a changed file with what
//! happened to it. One look for all of them.

use std::path::Path;
use std::rc::Rc;

use oxide_render::Icon;
use oxide_ui::icons;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Size, Style};
use oxide_ui::kit::widgets::{Card, CardRow, IconBadge, Label, Lead, Panel, Tag};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint};
use oxide_vcs::{Commit, Ref, RefKind, StatusKind};

/// The icon of a file with this name.
pub(crate) type IconFor = Rc<dyn Fn(&str) -> Icon>;

pub(crate) fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs() as i64)
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

/// The frame a list of cards is in: rounded, with room for the rounded
/// selection.
pub(crate) fn frame(width: Dimension, height: Dimension) -> Panel {
    let p = px(4.0);
    Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size { width, height },
        padding: oxide_ui::kit::taffy::Rect {
            left: p,
            right: p,
            top: p,
            bottom: p,
        },
        ..Default::default()
    })
    .background(theme::PANEL)
    .border(1.0, theme::BORDER_STRONG)
    .rounded(9.0)
}

/// Cards that belong together, in a frame of their own.
pub(crate) fn group(tree: &mut WidgetTree, parent: WidgetId, cards: Vec<CardRow>) -> WidgetId {
    let look = Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    });
    let look = look.background(theme::CARD).rounded(8.0);
    let of = tree.add_child(parent, look.border(1.0, theme::BORDER_STRONG));
    for card in cards {
        tree.add_child(of, Card::new(card).bare());
    }
    of
}

/// A warning worth stopping at, over what it's about.
pub(crate) fn warning(tree: &mut WidgetTree, parent: WidgetId, text: &str) {
    let look = Panel::new(Style {
        align_items: AlignItems::CENTER,
        flex_shrink: 0.0,
        gap: Size {
            width: px(10.0),
            height: px(0.0),
        },
        padding: oxide_ui::kit::taffy::Rect {
            left: px(10.0),
            right: px(12.0),
            top: px(8.0),
            bottom: px(8.0),
        },
        ..Default::default()
    });
    let look = look.background(theme::BANNER_WARNING).rounded(8.0);
    let row = tree.add_child(parent, look.border(1.0, theme::BANNER_WARNING_BORDER));
    let badge = IconBadge::new(icons::problem_warning(), theme::WARNING);
    tree.add_child(row, badge.size(26.0));
    let words = Label::new(text).color(theme::UI_TEXT);
    tree.add_child(row, words.wrap(f32::INFINITY));
}

/// What went wrong, under the fields it's about.
pub(crate) fn error(tree: &mut WidgetTree, parent: WidgetId, text: &str) {
    let look = Panel::new(Style {
        flex_shrink: 0.0,
        padding: oxide_ui::kit::taffy::Rect {
            left: px(12.0),
            right: px(12.0),
            top: px(8.0),
            bottom: px(8.0),
        },
        ..Default::default()
    });
    let look = look
        .background(Paint::Faded(theme::ERROR_TEXT, 0.12))
        .rounded(8.0);
    let of = tree.add_child(
        parent,
        look.border(1.0, Paint::Faded(theme::ERROR_TEXT, 0.4)),
    );
    let words = Label::new(text).color(theme::ERROR_TEXT);
    tree.add_child(of, words.wrap(f32::INFINITY));
}

/// Something quiet over a list or a field: what it holds.
pub(crate) fn caption(tree: &mut WidgetTree, parent: WidgetId, text: &str) {
    let look = Label::new(text).size(12.0).color(theme::UI_TEXT_SECONDARY);
    tree.add_child(parent, look);
}

/// The tags of the branches and tags at `commit`, and of what it is.
fn tags(commit: &Commit, refs: &[Ref]) -> Vec<Tag> {
    let change = commit.change.as_ref();
    let mut out = Vec::new();
    if change.is_some_and(|c| c.conflict) {
        out.push(Tag::new("Conflicts", theme::ERROR_TEXT));
    }
    if change.is_some_and(|c| c.current) {
        out.push(Tag::new("Current", theme::POSITIVE));
    }
    for kind in [RefKind::Local, RefKind::Remote, RefKind::Tag] {
        let color = match kind {
            RefKind::Local => theme::GRAPH_1,
            RefKind::Remote => theme::GRAPH_4,
            _ => theme::GRAPH_5,
        };
        let here = refs.iter().filter(|r| r.kind == kind);
        let here = here.filter(|r| r.commit == commit.id);
        out.extend(here.map(|r| Tag::new(r.name.as_str(), color)));
    }
    out
}

/// What a commit without a message is called.
pub(crate) fn title(commit: &Commit) -> String {
    match commit.summary.trim() {
        "" => "(no description)".into(),
        summary => summary.into(),
    }
}

/// `commit`, on a line of the log's.
pub(crate) fn commit(commit: &Commit, refs: &[Ref], now: i64) -> CardRow {
    let current = commit.change.as_ref().is_some_and(|c| c.current);
    let when = (commit.time > 0).then(|| crate::log::relative_when(commit, now));
    let who = Some(commit.author.clone()).filter(|a| !a.is_empty());
    let detail: Vec<String> = who.into_iter().chain(when).collect();
    CardRow {
        lead: Lead::Dot {
            color: theme::GRAPH_1.into(),
            ring: current,
            above: false,
            below: false,
        },
        title: title(commit),
        tags: tags(commit, refs),
        detail: detail.join(" \u{b7} "),
        note: commit.shown_id().to_string(),
        check: None,
    }
}

/// Draw `cards` as one line: each joined to the next.
pub(crate) fn joined(mut cards: Vec<CardRow>) -> Vec<CardRow> {
    let last = cards.len().saturating_sub(1);
    for (i, card) in cards.iter_mut().enumerate() {
        if let Lead::Dot { above, below, .. } = &mut card.lead {
            (*above, *below) = (i > 0, i < last);
        }
    }
    cards
}

/// The most of a dialog's commits shown before the rest are counted.
const SHOWN: usize = 4;

/// The commits `ids` in the log's order, on one line down to the one that
/// takes them in, if that's `into`. Those not in the log aren't shown.
pub(crate) fn merged(
    commits: &[Commit],
    refs: &[Ref],
    ids: &[String],
    into: Option<&str>,
) -> Vec<CardRow> {
    let now = now();
    let of = commits.iter().filter(|c| ids.contains(&c.id));
    let mut cards: Vec<CardRow> = of.map(|c| commit(c, refs, now)).collect();
    let more = cards.len().saturating_sub(SHOWN);
    if more > 0 {
        cards.truncate(SHOWN);
        if let Some(last) = cards.last_mut() {
            last.tags
                .push(Tag::new(format!("+{more} more"), theme::UI_TEXT_SECONDARY));
        }
    }
    if let Some(c) = into.and_then(|into| commits.iter().find(|c| c.id == into)) {
        let mut card = commit(c, refs, now);
        card.tags
            .insert(0, Tag::new("Takes them in", theme::GRAPH_3));
        if cards.len() == 1 {
            card.tags[0].text = "Takes it in".into();
        }
        cards.push(card);
    }
    joined(cards)
}

/// What happened to a file, and its color.
pub(crate) fn happened(kind: StatusKind) -> (&'static str, Paint) {
    match kind {
        StatusKind::Added => ("Added", theme::VCS_ADDED.into()),
        StatusKind::Deleted => ("Deleted", theme::VCS_DELETED.into()),
        StatusKind::Renamed => ("Renamed", theme::VCS_MODIFIED.into()),
        _ => ("Modified", theme::VCS_MODIFIED.into()),
    }
}

/// The file at `path`: its name, and the folder it's in under it.
pub(crate) fn file(path: &str, icon_for: &IconFor, tags: Vec<Tag>) -> CardRow {
    let shown = Path::new(path);
    let name = shown.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_else(|| path.to_string());
    let folder = shown.parent().map(|p| p.display().to_string());
    CardRow {
        lead: Lead::Icon(icon_for(&name)),
        title: name,
        tags,
        detail: folder.unwrap_or_default(),
        ..Default::default()
    }
}

/// "1 change", "3 changes".
pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cards_say() {
        let mut c = Commit {
            id: "0123456789".into(),
            author: "Ann".into(),
            summary: "Sort notes".into(),
            change: Some(oxide_vcs::LogChange {
                id: "kkkk".into(),
                current: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let main = Ref {
            name: "main".into(),
            commit: c.id.clone(),
            kind: RefKind::Local,
        };
        let card = commit(&c, std::slice::from_ref(&main), 0);
        assert_eq!(card.spoken(), "Sort notes, Current, main, Ann, kkkk");
        c.summary = " ".into();
        assert_eq!(commit(&c, &[], 0).title, "(no description)");
        let chain = joined(vec![card.clone(), card.clone(), card]);
        let ends = |c: &CardRow| match c.lead {
            Lead::Dot { above, below, .. } => (above, below),
            _ => panic!("no dot"),
        };
        let ends: Vec<_> = chain.iter().map(ends).collect();
        assert_eq!(ends, [(false, true), (true, true), (true, false)]);
        let icon: IconFor = Rc::new(|_: &str| icons::text().clone());
        let f = file("src/a/b.txt", &icon, Vec::new());
        assert_eq!((f.title.as_str(), f.detail.as_str()), ("b.txt", "src/a"));
        assert_eq!(file("b.txt", &icon, Vec::new()).detail, "");
    }
}
