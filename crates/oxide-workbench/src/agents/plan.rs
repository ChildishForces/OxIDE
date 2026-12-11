//! An agent's plan for your review (D-323): in plan mode the agent ends by
//! asking to leave it, a permission request on a `switch_mode` tool call
//! that carries the plan (the Claude Code adapter's ExitPlanMode, "Ready to
//! code?"). Shown as a card above the composer, beside the questions'
//! (D-322): the plan rendered as a document, then Request changes (a field
//! for what should change, sent once the agent has stopped) and the
//! agent's ways to accept ("Accept", "Accept and use auto mode"), its
//! preferred one the default button.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_acp::PermissionOption;
use oxide_render::Quad;
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::widgets::{Button, DocPopup, Label, Panel, ScrollView, TextField};
use oxide_ui::kit::{AccessCx, Action, DrawCx, EventCx, Widget, WidgetId, WidgetTree, actions};
use serde_json::Value;

const CARD_BG: oxide_ui::theme::Token = oxide_ui::theme::CARD;
const CARD_BORDER: oxide_ui::theme::Token = oxide_ui::theme::BORDER_STRONG;
const DOC_BG: oxide_ui::theme::Token = oxide_ui::theme::CODE_BLOCK;
const STRONG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const PAD: f32 = 12.0;
/// The plan's room before it scrolls.
const PLAN_MAX_H: f32 = 360.0;

/// A plan waiting for review: the agent's request, the plan, its options.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlanAsk {
    pub(super) id: Value,
    pub(super) title: String,
    pub(super) plan: String,
    pub(super) options: Vec<PermissionOption>,
}

/// How the review ended.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    /// An accept option chosen, and what the log says.
    Accept { option: String, label: String },
    /// Keep planning (the reject option), with what should change.
    Changes {
        option: Option<String>,
        feedback: String,
    },
}

/// The plan a permission request is for, if it is one: a `switch_mode`
/// tool call carrying text (its content, else a `plan` in its input).
pub(super) fn plan_text(
    kind: &str,
    content: &[oxide_acp::ToolContent],
    raw_input: Option<&Value>,
) -> Option<String> {
    if kind != "switch_mode" {
        return None;
    }
    let text: String = content
        .iter()
        .filter_map(|c| match c {
            oxide_acp::ToolContent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let text = if text.trim().is_empty() {
        raw_input
            .and_then(|v| v["plan"].as_str())
            .unwrap_or("")
            .to_string()
    } else {
        text
    };
    (!text.trim().is_empty()).then(|| text.trim().to_string())
}

/// An accept option's label: "Accept" for the plain one, "Accept and use
/// auto mode" for "Yes, and use auto mode", "Accept, clear context…" for
/// "Yes, clear context…"; another wording as the agent gave it.
pub(super) fn accept_label(o: &PermissionOption) -> String {
    let name = o.name.trim();
    if let Some(rest) = name.strip_prefix("Yes, and ") {
        format!("Accept and {rest}")
    } else if o.kind == "allow_once" {
        "Accept".into()
    } else if let Some(rest) = name.strip_prefix("Yes, ") {
        format!("Accept, {rest}")
    } else {
        name.to_string()
    }
}

fn is_reject(o: &PermissionOption) -> bool {
    o.kind.starts_with("reject")
}

#[derive(Default)]
struct State {
    outcome: Option<Outcome>,
    /// Request changes opened its field.
    changing: bool,
    /// Bumped when `changing` flips.
    version: u64,
}

/// The card's surface and its keys: Escape closes the field for changes,
/// Enter in it sends them.
struct PlanFrame {
    state: Rc<RefCell<State>>,
    reject: Option<String>,
    field: Rc<std::cell::Cell<Option<WidgetId>>>,
    feedback: Rc<RefCell<String>>,
}

impl Widget for PlanFrame {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(PAD);
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            gap: oxide_ui::kit::taffy::Size {
                width: p,
                height: LengthPercentage::length(10.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(8.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(b, CARD_BG.get())
                .rounded(4.0)
                .border(1.0, CARD_BORDER.get()),
        );
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut s = self.state.borrow_mut();
        if !s.changing {
            return false;
        }
        if *action == actions::CANCEL {
            s.changing = false;
            s.version += 1;
        } else if *action == actions::INSERT_NEWLINE {
            s.outcome = Some(Outcome::Changes {
                option: self.reject.clone(),
                feedback: self.feedback.borrow().trim().to_string(),
            });
        } else {
            return false;
        }
        let _ = self.field.get();
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        self.state.borrow().changing
            && (*action == actions::CANCEL || *action == actions::INSERT_NEWLINE)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Form);
        cx.node.set_label("Plan");
    }

    oxide_ui::impl_as_any!();
}

/// The card, built in `parent`.
pub(super) struct PlanCard {
    pub(super) id: Value,
    state: Rc<RefCell<State>>,
    feedback: Rc<RefCell<String>>,
    frame: WidgetId,
    changes_row: WidgetId,
    field: WidgetId,
    /// "Request changes" / "Send changes" and the accept buttons.
    pub(super) request: WidgetId,
    accepts: Vec<WidgetId>,
    /// The preferred accept button (focused when the card appears).
    primary: Option<WidgetId>,
    shown: Option<u64>,
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

impl PlanCard {
    /// The card for `ask` in `parent`; links in the plan go to `on_link`
    /// (D-1161).
    pub(super) fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        ask: &PlanAsk,
        on_link: impl Fn(&str) + 'static,
    ) -> Self {
        let state: Rc<RefCell<State>> = Rc::default();
        let feedback: Rc<RefCell<String>> = Rc::default();
        let reject = ask
            .options
            .iter()
            .find(|o| is_reject(o))
            .map(|o| o.id.clone());
        let field_cell: Rc<std::cell::Cell<Option<WidgetId>>> = Rc::default();
        let frame = tree.add_child(
            parent,
            PlanFrame {
                state: state.clone(),
                reject: reject.clone(),
                field: field_cell.clone(),
                feedback: feedback.clone(),
            },
        );
        // "Plan", and what the agent asks.
        let head = tree.add_child(frame, Panel::new(row(8.0)));
        tree.add_child(head, super::IconView(oxide_ui::icons::doc_read().clone()));
        tree.add_child(head, Label::new("Plan").color(STRONG).bold());
        if !ask.title.trim().is_empty() {
            tree.add_child(head, Label::new(ask.title.trim()).color(MUTED));
        }
        // The plan, as a document, scrolling past its room.
        let room = tree.add_child(
            frame,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                max_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::auto(),
                    height: LengthPercentageAuto::length(PLAN_MAX_H),
                },
                ..Default::default()
            })
            .background(DOC_BG)
            // Rounded edges over what scrolls (D-325): an island's corners
            // are drawn over its content, in the card's colour, and
            // repainted after a scroll's blit (D-108).
            .island(8.0, CARD_BG),
        );
        let scroll = tree.add_child(room, ScrollView::new());
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(12.0),
                    right: LengthPercentage::length(12.0),
                    top: LengthPercentage::length(8.0),
                    bottom: LengthPercentage::length(10.0),
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        );
        tree.add_child(
            doc,
            DocPopup::embedded(&ask.plan, None)
                .document()
                .on_link(on_link),
        );
        // What should change (opened by Request changes).
        let changes_row = tree.add_child(
            frame,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                ..Default::default()
            }),
        );
        let fb = feedback.clone();
        let field = tree.add_child(
            changes_row,
            TextField::new("What should change? (Enter sends it once the agent has stopped)")
                .on_change(move |_, t| *fb.borrow_mut() = t.to_string()),
        );
        field_cell.set(Some(field));
        tree.set_hidden(changes_row, true);
        // Request changes, then the ways to accept (the preferred last,
        // the default button).
        let actions_row = tree.add_child(
            frame,
            Panel::new(Style {
                justify_content: JustifyContent::FLEX_END,
                ..row(8.0)
            }),
        );
        let s = state.clone();
        let fb = feedback.clone();
        let rj = reject.clone();
        let request = tree.add_child(
            actions_row,
            super::FlatButton::new(
                None,
                vec![(
                    "Request changes".into(),
                    oxide_ui::theme::UI_TEXT_DIM.into(),
                )],
                move || {
                    let mut st = s.borrow_mut();
                    if st.changing {
                        st.outcome = Some(Outcome::Changes {
                            option: rj.clone(),
                            feedback: fb.borrow().trim().to_string(),
                        });
                    } else {
                        st.changing = true;
                        st.version += 1;
                    }
                },
            ),
        );
        tree.set_hidden(request, reject.is_none());
        let accept: Vec<&PermissionOption> = ask.options.iter().filter(|o| !is_reject(o)).collect();
        let mut accepts = Vec::new();
        let mut primary = None;
        // The agent lists its preferred way first: shown last, as the
        // default button.
        for (i, o) in accept.iter().enumerate().rev() {
            let label = accept_label(o);
            let s = state.clone();
            let (option, l) = (o.id.clone(), label.clone());
            let mut b = Button::new(label).on_click(move |_| {
                s.borrow_mut().outcome = Some(Outcome::Accept {
                    option: option.clone(),
                    label: l.clone(),
                });
            });
            if i == 0 {
                b = b.default_button();
            }
            let id = tree.add_child(actions_row, b);
            if i == 0 {
                primary = Some(id);
            }
            accepts.push(id);
        }
        Self {
            id: ask.id.clone(),
            state,
            feedback,
            frame,
            changes_row,
            field,
            request,
            accepts,
            primary,
            shown: None,
        }
    }

    /// Request changes pressed: the field opens.
    #[cfg(test)]
    pub(super) fn request_changes(&self) {
        let mut s = self.state.borrow_mut();
        s.changing = true;
        s.version += 1;
    }

    /// The button to focus when the card appears (Enter accepts).
    pub(super) fn primary(&self) -> Option<WidgetId> {
        self.primary
    }

    /// Each frame: the field for changes as asked; how the review ended,
    /// once.
    pub(super) fn sync(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let (version, changing) = {
            let s = self.state.borrow();
            (s.version, s.changing)
        };
        if self.shown != Some(version) {
            self.shown = Some(version);
            tree.set_hidden(self.changes_row, !changing);
            if let Some(l) = tree.get_mut::<super::FlatButton>(self.request) {
                l.set_runs(vec![(
                    if changing {
                        "Send changes"
                    } else {
                        "Request changes"
                    }
                    .into(),
                    oxide_ui::theme::UI_TEXT_DIM.into(),
                )]);
            }
            // Accepting while writing changes would drop them.
            for &b in &self.accepts {
                if let Some(x) = tree.get_mut::<Button>(b) {
                    x.set_enabled(!changing);
                }
            }
            if changing {
                tree.set_focus(Some(self.field));
            } else if let Some(p) = self.primary {
                if tree.focused() == Some(self.field) {
                    tree.set_focus(Some(p));
                }
                if let Some(t) = tree.get_mut::<TextField>(self.field) {
                    t.set_text("");
                }
                self.feedback.borrow_mut().clear();
            }
            let f = tree.frame(self.frame);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        self.state.borrow_mut().outcome.take()
    }

    pub(super) fn remove(self, tree: &mut WidgetTree) {
        let f = tree.frame(self.frame);
        tree.remove(self.frame);
        tree.invalidate(f);
        tree.set_needs_layout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(id: &str, name: &str, kind: &str) -> PermissionOption {
        PermissionOption {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
        }
    }

    #[test]
    fn plans_are_recognised_and_options_named() {
        use oxide_acp::ToolContent;
        let content = vec![ToolContent::Text("# Plan\n\n1. Add a store".into())];
        assert_eq!(
            plan_text("switch_mode", &content, None).as_deref(),
            Some("# Plan\n\n1. Add a store")
        );
        assert_eq!(plan_text("edit", &content, None), None, "not a plan");
        let input = serde_json::json!({"plan": "Do it"});
        assert_eq!(
            plan_text("switch_mode", &[], Some(&input)).as_deref(),
            Some("Do it")
        );
        assert_eq!(
            plan_text("switch_mode", &[], None),
            None,
            "a mode switch without a plan"
        );
        assert_eq!(
            accept_label(&opt("a", "Yes, and use auto mode", "allow_always")),
            "Accept and use auto mode"
        );
        assert_eq!(
            accept_label(&opt("d", "Yes, manually approve edits", "allow_once")),
            "Accept"
        );
        assert_eq!(
            accept_label(&opt(
                "c",
                "Yes, clear context (40% used) and use auto mode",
                "allow_always"
            )),
            "Accept, clear context (40% used) and use auto mode"
        );
        assert_eq!(
            accept_label(&opt("x", "Go ahead", "allow_always")),
            "Go ahead"
        );
    }

    /// Accept buttons answer with their option; Request changes opens the
    /// field, and sending answers the reject option with what was typed;
    /// Escape closes it.
    #[test]
    fn the_card_answers() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let ask = PlanAsk {
            id: serde_json::json!(7),
            title: "Ready to code?".into(),
            plan: "1. Add a store".into(),
            options: vec![
                opt("exit-plan-auto", "Yes, and use auto mode", "allow_always"),
                opt(
                    "exit-plan-default",
                    "Yes, manually approve edits",
                    "allow_once",
                ),
                opt("reject", "No, keep planning", "reject_once"),
            ],
        };
        let mut card = PlanCard::build(&mut tree, root, &ask, |_| {});
        assert_eq!(card.sync(&mut tree), None);
        assert!(tree.is_hidden(card.changes_row));
        // The preferred (auto) is the default button, last.
        let primary = card.primary().unwrap();
        assert_eq!(*card.accepts.last().unwrap(), primary);
        tree.set_focus(Some(primary));
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            card.sync(&mut tree),
            Some(Outcome::Accept {
                option: "exit-plan-auto".into(),
                label: "Accept and use auto mode".into()
            })
        );
        // Request changes: the field opens, focused; Escape closes it.
        card.state.borrow_mut().changing = true;
        card.state.borrow_mut().version += 1;
        card.sync(&mut tree);
        assert!(!tree.is_hidden(card.changes_row));
        assert_eq!(tree.focused(), Some(card.field));
        tree.perform_action(&actions::CANCEL);
        card.sync(&mut tree);
        assert!(tree.is_hidden(card.changes_row));
        // Again, typed and sent with Enter.
        card.state.borrow_mut().changing = true;
        card.state.borrow_mut().version += 1;
        card.sync(&mut tree);
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "Use SQLite, not Postgres".into(),
        )));
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            card.sync(&mut tree),
            Some(Outcome::Changes {
                option: Some("reject".into()),
                feedback: "Use SQLite, not Postgres".into()
            })
        );
    }
}
