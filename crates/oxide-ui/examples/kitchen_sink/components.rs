//! The components: each widget's page (what it's for, its playground,
//! variants and guidelines).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::icons;
use oxide_ui::kit::taffy::{
    Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect as TaffyRect, Size,
    Style,
};
use oxide_ui::kit::widgets::{
    Avatar, Button, ButtonSize, Card, CardRow, ColorPicker, ColorWell, ContextMenu, Disclosure,
    DocPopup, DragHandle, FadeIn, Hairline, IconBadge, IconBar, Label, Lead, Link, ListEditor,
    ListItems, ListView, MemoryOutline, MemoryTable, MenuEntry, MenuRow, NavItem, OutlineTable,
    Panel, Pill, PopUpButton, PopupItem, PopupList, ProgressBar, Prose, RadioGroup, ReorderStack,
    SearchField, SegmentedControl, Shimmer, Slider, Spinner, TabBar, TabItem, TableView, Tag,
    TextField, Toast, ToastLevel, Toggle, Tooltip, Waveform, scroll_view, split_view,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, FolderKind, Node, NodeState, ScanRules, TreeView};

use crate::chrome::{Scene, Scenery, column, pad, row, sized, wide};
use crate::{Ctx, Knob, Knobs, Request, Requests, Story, log};

/// A captioned example in a page's gallery; returns its body (a wrapping
/// row) inside a card.
fn section(tree: &mut WidgetTree, parent: WidgetId, caption: &str) -> WidgetId {
    let mut st = column(14.0);
    st.padding = pad(16.0, 20.0, 20.0, 20.0);
    let s = tree.add_child(parent, crate::chrome::card(st));
    tree.add_child(
        s,
        Label::new(caption)
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(s, Panel::new(row(12.0)))
}

/// A Rust string literal.
fn lit(s: &str) -> String {
    format!("{s:?}")
}

pub fn stories() -> Vec<Story> {
    vec![
        // ── Actions
        Story {
            group: "Actions",
            name: "Button",
            icon: icons::general_add,
            lead: "A push button starts an action right away. Use it in dialogs, forms and empty states; a toolbar uses an icon bar instead. It's frosted glass whose edge takes the colors around it; its light runs along its rim as you hover, and it swells a little as you press. Plain or default, outlined, Regular or Compact, and any of them can be split with a ▾ menu.",
            api: "kit::widgets::Button",
            refs: &["D-276", "D-420", "D-421", "D-573", "D-1798335386"],
            knobs: &[
                Knob::Text("Title", "Save Changes"),
                Knob::Choice("Kind", &["Plain", "Default"], 1),
                Knob::Choice("Size", &["Regular", "Compact"], 0),
                Knob::Toggle("Outlined", false),
                Knob::Toggle("Split (menu)", false),
                Knob::Toggle("Icon", false),
                Knob::Toggle("Disabled", false),
                Knob::Toggle("Loading", false),
            ],
            play: Some(play_button),
            code: code_button,
            gallery: Some(buttons),
            dos: &[
                "Title a button with a verb for what it does: Delete, Run Tests, Open Settings.",
                "Make one button per dialog the default (Return presses it), usually the one that goes on.",
                "Disable a button whose action can't run now, and say why nearby.",
                "Show loading on the button that started a wait (Install, Sign In) while it runs, and stop when it's done or failed.",
                "Outline a button that sits on a colored or busy surface, or that should weigh less than its neighbors.",
            ],
            donts: &[
                "Make a destructive action the default button.",
                "Use buttons for navigation (that's a link) or for options (a toggle or segmented control).",
                "Put more than one default button in view.",
            ],
        },
        Story {
            group: "Actions",
            name: "Split button",
            icon: icons::tool_window_agents,
            lead: "An action and a menu of alternatives in one button: click the title for the usual case, the chevron for the others (New Session, Run All Tests). It's a `Button` with `.menu(..)`, so it comes in every button variant; the Agents panel's is outlined and Compact.",
            api: "kit::widgets::Button::menu",
            refs: &["D-392", "D-421"],
            knobs: &[
                Knob::Text("Title", "New Session"),
                Knob::Choice("Kind", &["Plain", "Default"], 0),
                Knob::Choice("Size", &["Regular", "Compact"], 1),
                Knob::Toggle("Outlined", true),
                Knob::Toggle("Split (menu)", true),
                Knob::Toggle("Icon", true),
                Knob::Toggle("Disabled", false),
                Knob::Toggle("Loading", false),
            ],
            play: Some(play_button),
            code: code_button,
            gallery: Some(split_buttons),
            dos: &[
                "Use it when one choice is far more common than the rest.",
                "Keep the action's title the same whichever alternative was last chosen.",
            ],
            donts: &[
                "Hide the only way to do something in the ▾ menu.",
                "Use it for a choice of state; that's a pop-up button.",
            ],
        },
        Story {
            group: "Actions",
            name: "Button over content",
            icon: icons::general_add,
            lead: "How a button's glass looks over a picture, a canvas or a document: it frosts what's under it and its edge takes the colors around it, lit from the top left. With `.capsule()` it has round ends, for one floating on its own.",
            api: "kit::widgets::Button::capsule",
            refs: &["D-1798329864", "D-1798335386"],
            knobs: &[
                Knob::Text("Title", "Ask Agent"),
                Knob::Choice("Over", &["Picture", "Beside one", "Stripes", "Plain"], 0),
                Knob::Choice("Shape", &["Capsule", "Rounded"], 0),
                Knob::Choice("Kind", &["Plain", "Default"], 0),
                Knob::Choice("Size", &["Regular", "Compact"], 0),
                Knob::Toggle("Split (menu)", false),
                Knob::Toggle("Icon", true),
                Knob::Toggle("Disabled", false),
                Knob::Toggle("Loading", false),
            ],
            play: Some(play_glass),
            code: code_button,
            gallery: Some(glass_buttons),
            dos: &[
                "Use a capsule for a control floating on its own, the usual corners beside other controls.",
                "Leave 20 px or so of the content showing around it: that's where its color comes from.",
            ],
            donts: &[
                "Use capsules in forms and dialogs, beside fields with square-ish corners.",
                "Float one over content that never stops moving: it repaints with whatever moves within 20 px of it.",
            ],
        },
        Story {
            group: "Actions",
            name: "Link",
            icon: icons::locate,
            lead: "Text that acts: goes somewhere or opens something, in a hint, an empty state or a notification.",
            api: "kit::widgets::Link",
            refs: &["D-239"],
            knobs: &[
                Knob::Text("Text", "Open Settings"),
                Knob::Toggle("Icon", false),
                Knob::Toggle("Focusable", true),
            ],
            play: Some(play_link),
            code: code_link,
            gallery: Some(links),
            dos: &[
                "Use a link inside or beside text: \"No run configurations. Add one\".",
                "Name where it goes or what opens.",
                "Make a link that stands on its own focusable, so Tab reaches it.",
            ],
            donts: &[
                "Use a link for the main action of a dialog: use a button.",
                "Write \"click here\".",
            ],
        },
        Story {
            group: "Content",
            name: "Avatar",
            icon: icons::general_user,
            lead: "A person in a circle: their picture once it has arrived, until then their login's initial on a color that login always gets. GitHub's authors beside their comments in a pull request's page.",
            api: "kit::widgets::Avatar",
            refs: &["D-1148"],
            knobs: &[
                Knob::Text("Login", "octocat"),
                Knob::Choice("Size", &["20", "26", "40"], 2),
                Knob::Toggle("Picture", false),
            ],
            play: Some(play_avatar),
            code: code_avatar,
            gallery: Some(avatars),
            dos: &[
                "Fetch the picture off the UI thread and hand it over with set_image.",
                "Put the login beside it, or in a tooltip: the picture alone may not say who.",
            ],
            donts: &[
                "Use it for things that aren't people (projects have their own tiles).",
                "Draw a picture larger than it was fetched: it blurs.",
            ],
        },
        Story {
            group: "Content",
            name: "Disclosure",
            icon: icons::chevron_right,
            lead: "A section's header that opens and closes it, for an accordion of sections that each hold a few fields: a pipeline's steps, a list of rules. Its chevron says whether it's open; a muted detail after the title sums up what's inside, so a closed section still says what it holds. A click, Space or Enter toggles it.",
            api: "kit::widgets::Disclosure, view::disclosure_section",
            refs: &["D-1061"],
            knobs: &[
                Knob::Text("Title", "Sign the app"),
                Knob::Text("Detail", "codesign --sign \"My ID\" dist/App.app"),
                Knob::Text("Placeholder", "Unnamed step"),
                Knob::Toggle("Open", false),
            ],
            play: Some(play_disclosure),
            code: code_disclosure,
            gallery: Some(disclosures),
            dos: &[
                "Sum up a section in its detail (its command, its value), so it reads without opening.",
                "Let sections open on their own; open a section the user just added.",
                "Put a section's own actions (move, remove) at the right of its header.",
            ],
            donts: &[
                "Hide the only field a form needs inside a closed section.",
                "Nest an accordion in an accordion.",
                "Use it for navigation between pages: that's a sidebar or tabs.",
            ],
        },
        Story {
            group: "Content",
            name: "Reorder by dragging",
            icon: icons::general_move_down,
            lead: "A column of items, each with a grip that drags it to a new place: a pipeline's steps, a list of rules. While it drags, a line shows where it would go; the drop tells the owner, who moves the item. With the grip focused, ↑ and ↓ move it one place, and the focus follows it.",
            api: "kit::widgets::ReorderStack, DragHandle; view::reorder_stack, drag_handle",
            refs: &["D-1062"],
            knobs: &[Knob::Text("First item", "Build")],
            play: Some(play_reorder),
            code: code_reorder,
            gallery: None,
            dos: &[
                "Put the grip at the start of the item's row, before anything else in it.",
                "Label the grip for assistive technology with what it moves (\"Reorder Build\").",
                "Move the item's whole state with it (whether it's open, what's selected).",
            ],
            donts: &[
                "Make dragging the only way to reorder: the arrow keys on the grip must work too.",
                "Start a drag from the whole row: it steals clicks from the row's controls.",
            ],
        },
        Story {
            group: "Content",
            name: "Prose",
            icon: icons::text,
            lead: "A paragraph that wraps to the room it's given, up to a readable width, with `code` in backticks set in the monospace font. Leads, notes and guidelines.",
            api: "kit::widgets::Prose",
            refs: &["D-399", "D-431"],
            knobs: &[
                Knob::Text(
                    "Text",
                    "Settings live in `settings.toml`; a project's own values override them.",
                ),
                Knob::Choice("Size", &["Body", "Lead"], 0),
            ],
            play: Some(play_prose),
            code: code_prose,
            gallery: Some(proses),
            dos: &[
                "Give long text a readable measure with `max_width` (about 720 px for a lead).",
                "Mark names, keys and paths as `code`.",
            ],
            donts: &[
                "Use it for Markdown with lists, links or headings: use a `DocPopup` document.",
                "Use it for a one-line title: use a label.",
            ],
        },
        Story {
            group: "Navigation",
            name: "Sidebar item",
            icon: icons::doc_read,
            lead: "A page in a sidebar: an icon and a title, filled when hovered and more strongly when it's the page shown. The style guide's and the Documentation window's page lists.",
            api: "kit::widgets::NavItem",
            refs: &["D-399", "D-431"],
            knobs: &[
                Knob::Text("Title", "Getting started"),
                Knob::Toggle("Selected", true),
            ],
            play: Some(play_nav_item),
            code: code_nav_item,
            gallery: Some(nav_items),
            dos: &[
                "Group items under small captions, in the order people read them.",
                "Select the page shown, and only that one (`set_selected`).",
            ],
            donts: &[
                "Use it for a tree of files or settings: use a tree view.",
                "Put actions in a sidebar list; an item opens a page.",
            ],
        },
        Story {
            group: "Actions",
            name: "Icon bar",
            icon: icons::run_run,
            lead: "A row or column of icon buttons: a toolbar, in groups, each able to be toggled on or disabled. Every button has a tooltip. A button can swap its icon on hover instead of filling a square: a round close button, as a tab's.",
            api: "kit::widgets::IconBar",
            refs: &["D-1098"],
            knobs: &[
                Knob::Choice("Orientation", &["Horizontal", "Vertical"], 0),
                Knob::Choice("Hover", &["Button", "Small"], 0),
                Knob::Toggle("Groups", true),
                Knob::Toggle("Debug on", true),
                Knob::Toggle("Stop disabled", true),
            ],
            play: Some(play_icon_bar),
            code: code_icon_bar,
            gallery: Some(icon_bars),
            dos: &[
                "Group related buttons, and order groups as a task flows (run, then stop).",
                "Disable a button that can't act rather than hiding it, so the bar doesn't shift.",
            ],
            donts: &[
                "Use an icon whose meaning isn't clear from its tooltip and context.",
                "Fill a bar with more than about eight buttons; move the rest to a ⋮ menu.",
            ],
        },
        // ── Inputs
        Story {
            group: "Inputs",
            name: "Toggle",
            icon: icons::actions_checked,
            lead: "A check box with a title: one setting, on or off, that takes effect at once or when the form is applied.",
            api: "kit::widgets::Toggle",
            refs: &[],
            knobs: &[
                Knob::Text("Title", "Show line numbers"),
                Knob::Toggle("On", true),
            ],
            play: Some(play_toggle),
            code: code_toggle,
            gallery: Some(toggles),
            dos: &[
                "Title a toggle with what being on means: Soft-wrap, Show whitespace.",
                "Stack toggles in a column, left-aligned, when there are several.",
            ],
            donts: &[
                "Use a negative title (\"Don't show…\"): on should mean more.",
                "Start an action from a toggle: use a button.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Radio group",
            icon: icons::actions_checked,
            lead: "One of a few options whose titles are too long for a segmented control, each with a round mark. The group is one Tab stop; the arrows move the choice.",
            api: "kit::widgets::RadioGroup",
            refs: &["D-276", "D-403"],
            knobs: &[
                Knob::Choice("Layout", &["Stacked", "Side by side"], 0),
                Knob::Choice("Options", &["Two", "Three", "Four"], 1),
            ],
            play: Some(play_radio),
            code: code_radio,
            gallery: Some(radios),
            dos: &[
                "Use it for two to five options that need a few words each, all worth seeing at once.",
                "Stack the options; put them side by side only when they're short.",
                "Choose a sensible default: a radio group always has one option chosen.",
            ],
            donts: &[
                "Use it for on or off: that's a toggle.",
                "Use it for many options: use a pop-up button.",
                "Start an action when an option is chosen; options are a state.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Segmented control",
            icon: icons::split_down,
            lead: "One of two to four options, all in view, the choice on glass that slides to it. For modes and views (Editor, Both, Preview).",
            api: "kit::widgets::SegmentedControl",
            refs: &["D-302", "D-1798414511"],
            knobs: &[
                Knob::Choice("Options", &["Two", "Three", "Four"], 1),
                Knob::Choice("Width", &["Snug", "Roomy"], 1),
            ],
            play: Some(play_segmented),
            code: code_segmented,
            gallery: Some(segmented),
            dos: &[
                "Keep titles short and alike in length.",
                "Use it where switching is instant and frequent.",
            ],
            donts: &[
                "Use it for more than four options: use a pop-up button.",
                "Use it for actions; every segment is a state.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Pop-up button",
            icon: icons::chevron_down,
            lead: "A button showing a choice, opening a menu of the others: one of many, where room is short (a build profile, a run configuration).",
            api: "kit::widgets::PopUpButton",
            refs: &[],
            knobs: &[
                Knob::Choice("Style", &["Framed", "Flat", "Flat, text hover"], 0),
                Knob::Choice("Size", &["Regular", "Small"], 0),
                Knob::Toggle("Chevron", true),
                Knob::Toggle("Icon", false),
                Knob::Toggle("Fonts", false),
            ],
            play: Some(play_popup_button),
            code: code_popup_button,
            gallery: Some(popup_buttons),
            dos: &[
                "Use the framed style in forms and the flat one in toolbars and headers.",
                "Use the small framed size in a toolbar or beside small fields and compact buttons.",
                "Give a font picker `.fonts(..)`, so each font shows in itself (D-1143).",
                "Order options as people think of them, not alphabetically by default.",
            ],
            donts: &[
                "Use it for two or three options that fit in view: use a segmented control.",
                "Put actions among the options.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Color picker",
            icon: icons::general_show,
            lead: "A color, picked or typed: a square of saturation and brightness at a hue, the hue and alpha strips, and the color written as HEX (with alpha), RGB, HSL, OKLCH or Oklab. A color well shows a color and opens the picker in a popup.",
            api: "kit::widgets::ColorPicker, ColorWell",
            refs: &["D-563"],
            knobs: &[Knob::Choice("Shown as", &["A color well", "The picker"], 0)],
            play: Some(play_color_picker),
            code: code_color_picker,
            gallery: Some(color_pickers),
            dos: &[
                "Use a color well where a color is one setting among others; it opens the picker when asked.",
                "Offer OKLCH where people tune colors by eye: its lightness and chroma behave as they look.",
            ],
            donts: &[
                "Leave out alpha where a color can be see-through.",
                "Show the picker open all the time for a setting that's rarely changed.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Number field",
            icon: icons::chevron_up,
            lead: "A number to type or step: a field with a stepper in its right end, behind a separator. Click the up or down chevron to step, drag up or down along it to scrub (Shift for finer), or press ↑ and ↓. A range keeps it in bounds; an integer field stays whole.",
            api: "kit::widgets::TextField::number",
            refs: &["D-561"],
            knobs: &[
                Knob::Choice("Kind", &["Decimal", "Integer"], 0),
                Knob::Choice("Range", &["Unbounded", "0 to 1"], 0),
                Knob::Choice("Size", &["Regular", "Small"], 1),
            ],
            play: Some(play_number_field),
            code: code_number_field,
            gallery: Some(number_fields),
            dos: &[
                "Pick a step people will want: a tenth for a fraction, one for a count.",
                "Give it a range when values outside one mean nothing (a color's 0 to 1).",
            ],
            donts: &[
                "Use it for a value people judge by eye rather than by number: use a slider.",
                "Make the step so small that stepping takes many clicks.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Slider",
            icon: icons::chevron_right,
            lead: "A value in a range, chosen by dragging: a font's weight, an amount. Click the track to jump, ← and → to nudge (a hundredth of the range, or its step).",
            api: "kit::widgets::Slider",
            refs: &["D-557"],
            knobs: &[
                Knob::Choice("Width", &["120", "160", "240"], 1),
                Knob::Choice("Steps", &["Continuous", "By 100"], 0),
            ],
            play: Some(play_slider),
            code: code_slider,
            gallery: Some(sliders),
            dos: &[
                "Show the value beside it when the number matters (a font's weight).",
                "Give it steps when only some values make sense.",
            ],
            donts: &[
                "Use it for exact numbers people type: use a field.",
                "Use it for a choice of a few options: use a segmented control.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Text field",
            icon: icons::edit,
            lead: "Text to type: a name, a path, a message. The placeholder says what goes in; the focus border eases in. Text longer than the field scrolls sideways, or, multiline, wraps and grows a line at a time. Small for toolbars and dense panes; dark (recessed) for a field that sits on a panel.",
            api: "kit::widgets::TextField",
            refs: &["D-276", "D-194", "D-407", "D-432"],
            knobs: &[
                Knob::Text("Placeholder", "Working directory"),
                Knob::Text(
                    "Value",
                    "~/Development/oxide/crates/oxide-ui/src/kit/widgets",
                ),
                Knob::Choice("Width", &["120", "220", "320"], 1),
                Knob::Choice("Overflow", &["Scroll", "Wrap and grow"], 0),
                Knob::Choice("Most lines", &["3", "6"], 0),
                Knob::Choice("Size", &["Regular", "Small"], 0),
                Knob::Choice("Look", &["Default", "Dark"], 0),
            ],
            play: Some(play_text_field),
            code: code_text_field,
            gallery: Some(text_fields),
            dos: &[
                "Size a field for what it holds: a port is narrow, a path is wide.",
                "Pair it with a label; a placeholder disappears as soon as you type.",
                "Make a field for prose or a message multiline, so it grows as people write; keep names, paths and values on one line.",
                "Use the small size beside other small controls (a toolbar, a pane's header), and the dark look on a panel, outside a form.",
            ],
            donts: &[
                "Let a multiline field grow without limit: give it a most, after which it scrolls.",
                "Put instructions only in the placeholder.",
                "Validate on every keystroke with an error before someone has finished typing.",
            ],
        },
        Story {
            group: "Inputs",
            name: "Search field",
            icon: icons::general_search,
            lead: "A search box: a magnifying glass, the query, a clear button, and option toggles (match case, words, regex). Framed in a panel; bare at the top of a popup. A leading button (search history) can take the glass's place. Small and dark (recessed) for a filter above a pane's list, as the Git log's branches. Multi-line, as the find bar's: a New Line button before the toggles, and the field grows a line for each line break.",
            api: "kit::widgets::SearchField",
            refs: &["D-432", "D-1097"],
            knobs: &[
                Knob::Text("Placeholder", "Search"),
                Knob::Toggle("Options", true),
                Knob::Toggle("Multi-line", false),
                Knob::Toggle("Bare", false),
                Knob::Choice("Size", &["Regular", "Small"], 0),
                Knob::Choice("Look", &["Default", "Dark"], 0),
            ],
            play: Some(play_search),
            code: code_search,
            gallery: Some(search_fields),
            dos: &[
                "Filter as people type; no Search button.",
                "Keep options' state where people can see it, as the toggles do.",
            ],
            donts: &[
                "Clear the field when results update.",
                "Frame a search field inside a popup; use the bare one.",
            ],
        },
        // ── Navigation
        Story {
            group: "Navigation",
            name: "Tabs",
            icon: icons::tool_window_project,
            lead: "Tab bars: open documents in the editor, views in a tool window or a page. Icons, modified and working marks, a dot when one waits for you, a count, close buttons; drag to reorder (only bars given on_reorder or on_drag).",
            api: "kit::widgets::TabBar",
            refs: &["D-358", "D-369", "D-474"],
            knobs: &[
                Knob::Choice("Size", &["Editor", "Tool window"], 0),
                Knob::Choice("Tabs", &["3", "6"], 1),
                Knob::Toggle("States", true),
                Knob::Toggle("Always show close", false),
            ],
            play: Some(play_tabs),
            code: code_tabs,
            gallery: Some(tabs),
            dos: &[
                "Show a modified mark on unsaved documents and a working one while something runs in them.",
                "Show the needs-input dot only while something waits for an answer from the user.",
                "Let tabs be reordered and closed with the middle button.",
            ],
            donts: &[
                "Use tabs for steps in a sequence.",
                "Color a tab's title except to flag a problem (an error in the file).",
            ],
        },
        // ── Collections
        Story {
            group: "Collections",
            name: "List",
            icon: icons::more_vertical,
            lead: "A virtualized list of rows: only those in view are drawn, so ten thousand cost what twenty do.",
            api: "kit::widgets::ListView",
            refs: &[],
            knobs: &[
                Knob::Choice("Rows", &["12", "1,000", "100,000"], 1),
                Knob::Text("Row title", "Row"),
            ],
            play: Some(play_list),
            code: code_list,
            gallery: Some(lists),
            dos: &[
                "Use it for one column of uniform rows; a table for several columns.",
                "Select on click and act on Enter or a double-click.",
                "Give rows a second line (`details`) when a title alone can't tell them apart.",
            ],
            donts: &["Lay out a long list from widgets one per row."],
        },
        Story {
            group: "Collections",
            name: "Cards",
            icon: icons::vcs_commit,
            lead: "What a thing looks like when a line of text isn't enough: a commit, a changed file, a remote. A lead (an icon, a dot on a line, a letter), a title with tags, a quieter second line, a note at the end. Listed, or one on its own.",
            api: "kit::widgets::{Card, CardRow, IconBadge, Lead, Pill, Tag}, ListView::cards",
            refs: &["D-1798567607"],
            knobs: &[
                Knob::Choice("Lead", &["Dot", "Icon", "Letter", "None"], 0),
                Knob::Text("Title", "Sort notes by name"),
                Knob::Text("Tag", "main"),
                Knob::Text("Second line", "Ada \u{b7} An hour ago"),
                Knob::Text("Note", "kxqpzrwt"),
            ],
            play: Some(play_card),
            code: code_card,
            gallery: Some(cards),
            dos: &[
                "Show in a dialog what it's about to change, rather than name it in a sentence.",
                "Give a tag the color its thing has elsewhere: a branch the log's, an added file its status's.",
                "Put a list of cards in a rounded frame with 4 px of room, so the rounded selection fits.",
            ],
            donts: &[
                "Use them for a long list of names: plain rows show three times as many.",
                "Say something only with a tag's color.",
            ],
        },
        Story {
            group: "Collections",
            name: "List editor",
            icon: icons::general_add,
            lead: "A list of values to add to, remove from and edit, as IntelliJ's lists with + and −: folders (+ asks with the system's panel) or free text (+ adds a row to type in). Rows are edited in place; ⌘N adds, ⌫ removes, Enter edits.",
            api: "kit::widgets::ListEditor, kit::view::list_editor",
            refs: &["D-782"],
            knobs: &[
                Knob::Choice("Items", &["Folders", "Text"], 0),
                Knob::Choice("Rows", &["None", "Three", "Eight"], 1),
                Knob::Toggle("Reorderable", false),
            ],
            play: Some(play_list_editor),
            code: code_list_editor,
            gallery: Some(list_editors),
            dos: &[
                "Use it for a setting that holds several values: folders, patterns, arguments.",
                "Say in the empty text what the list holds (\"No trusted locations\").",
                "Turn on Move Up and Down only when the order matters.",
            ],
            donts: &[
                "Pack several values into one text field with separators.",
                "Use it for a long, fixed list to choose from: use a list or a table.",
            ],
        },
        Story {
            group: "Collections",
            name: "Table",
            icon: icons::tool_window_structure,
            lead: "Editable, windowed rows and columns: select, type to edit, ⌘C/⌘V as TSV, sort, filter and resize. Right-click for rows and columns.",
            api: "kit::widgets::TableView",
            refs: &["D-386"],
            knobs: &[
                Knob::Choice("Rows", &["50", "10,000"], 1),
                Knob::Toggle("Filter", true),
            ],
            play: Some(play_table),
            code: code_table,
            gallery: None,
            dos: &[
                "Give columns names people use, and right-align numbers.",
                "Put a filter above long tables.",
            ],
            donts: &["Use a table for a single column: use a list."],
        },
        Story {
            group: "Collections",
            name: "Outline Table",
            icon: icons::tool_window_structure,
            lead: "A tree with columns, edited in place: nested keys and values. A cell is text, a choice or fixed; what the model refuses stays in its editor, with the reason under it (type letters for a number).",
            api: "kit::widgets::OutlineTable",
            refs: &["D-1797851285"],
            knobs: &[Knob::Toggle("Expanded", true), Knob::Toggle("Filter", true)],
            play: Some(play_outline),
            code: code_outline,
            gallery: None,
            dos: &[
                "Give each row a key that lasts: open rows and the selection are kept by it.",
                "Say why a value is refused in a few words; they show under the cell.",
            ],
            donts: &["Use it for rows that don't nest: use a table."],
        },
        Story {
            group: "Collections",
            name: "Tree",
            icon: icons::folder,
            lead: "Hierarchies: files, structure, results by file. Icons, right-aligned details (lines added and removed), folders marked by kind, a row's state on its icon (a spinner while it works, a dot when it waits for you).",
            api: "oxide_ui::tree::TreeView",
            refs: &["D-229", "D-382", "D-1039"],
            knobs: &[
                Knob::Toggle("Icons", true),
                Knob::Toggle("Details", true),
                Knob::Toggle("Expanded", true),
                Knob::Toggle("Checkboxes", false),
                Knob::Toggle("States", true),
            ],
            play: Some(play_tree),
            code: code_tree,
            gallery: Some(trees),
            dos: &[
                "Keep a node's details short and right-aligned; long names scroll out from under them.",
                "Remember what was expanded.",
                "Show a row's state on its icon (set_node_states), with its words for the tooltip and screen readers, rather than in a column that takes the name's room.",
            ],
            donts: &["Nest more than a few levels without a reason; flatten or group."],
        },
        // ── Layout
        Story {
            group: "Layout",
            name: "Panel",
            icon: icons::preview,
            lead: "The container everything sits in: a fill, a border, rounded corners, or an island. Lays its children out with flexbox.",
            api: "kit::widgets::Panel",
            refs: &["D-108"],
            knobs: &[
                Knob::Toggle("Fill", true),
                Knob::Toggle("Border", true),
                Knob::Choice("Radius", &["0", "5", "10", "16"], 2),
                Knob::Choice("Fill color", &["CARD", "FILL", "POPUP", "SHELL"], 0),
            ],
            play: Some(play_panel),
            code: code_panel,
            gallery: Some(panels),
            dos: &[
                "Use an island for a top-level area (the editor, a tool window).",
                "Nest panels for layout freely: one without a fill or border draws nothing.",
            ],
            donts: &["Stack borders: a bordered panel in a bordered panel reads as a double line."],
        },
        Story {
            group: "Layout",
            name: "Scroll view",
            icon: icons::general_scroll_down,
            lead: "A document taller (or wider) than its view, with overlay scrollbars. Scrolls by moving drawn pixels, so it stays smooth at 120 Hz.",
            api: "kit::widgets::scroll_view",
            refs: &["D-056"],
            knobs: &[Knob::Choice("Lines", &["10", "50", "500"], 1)],
            play: Some(play_scroll),
            code: code_scroll,
            gallery: None,
            dos: &["Keep only scrolling content inside it: fixed headers and borders go outside."],
            donts: &["Nest scroll views that scroll the same way."],
        },
        Story {
            group: "Layout",
            name: "Split view",
            icon: icons::split_right,
            lead: "Two panes and a divider to drag: the leading one sized, the trailing one taking the rest.",
            api: "kit::widgets::split_view",
            refs: &[],
            knobs: &[
                Knob::Choice("Leading width", &["140", "220", "300"], 1),
                Knob::Choice("Least width", &["60", "120"], 0),
            ],
            play: Some(play_split_view),
            code: code_split_view,
            gallery: None,
            dos: &[
                "Remember where people put the divider.",
                "Give each pane a least width so neither collapses to nothing.",
            ],
            donts: &["Split a narrow area that can't hold both panes."],
        },
        Story {
            group: "Layout",
            name: "Weighted row",
            icon: icons::general_filter,
            lead: "A row or column whose children each have a weight: when they don't all fit, the lowest weights are dropped until the rest do, and come back when there's room. A toolbar keeps Run and Debug as it narrows and lets Profile go. A child without a weight always stays.",
            api: "kit::widgets::Panel::weighted_row",
            refs: &["D-422"],
            knobs: &[
                Knob::Choice("Room", &["560", "420", "320", "220"], 0),
                Knob::Choice("Gap", &["4", "8", "16"], 1),
            ],
            play: Some(play_weighted),
            code: code_weighted,
            gallery: None,
            dos: &[
                "Weigh by how often people need each item: the everyday ones highest.",
                "Leave the item that says where you are (a title, a breadcrumb) unweighted, so it always stays.",
                "Put the dropped items somewhere else too (a menu or the Find Action list), so narrowing never takes a command away.",
            ],
            donts: &[
                "Drop something whose absence changes what the rest mean.",
                "Use it for content people read (prose, lists); that wraps or scrolls instead.",
            ],
        },
        // ── Content
        Story {
            group: "Content",
            name: "Label",
            icon: icons::text,
            lead: "Text in the UI font: titles, captions, values. Where it may not fit, it can elide with \"…\" or wrap.",
            api: "kit::widgets::Label",
            refs: &["D-295"],
            knobs: &[
                Knob::Text("Text", "Indexing project files"),
                Knob::Choice("Size", &["11", "13", "16", "22"], 1),
                Knob::Toggle("Bold", false),
                Knob::Choice("Color", &["Text", "Secondary", "Muted", "Link", "Error"], 0),
                Knob::Toggle("Elide to 160 px", false),
                Knob::Toggle("Wrap at 160 px", false),
            ],
            play: Some(play_label),
            code: code_label,
            gallery: Some(labels),
            dos: &[
                "Use `elide()` for anything that may not fit on its one line, such as names and paths.",
                "Use `wrap()` for a sentence in a dialog or a form, above all one that names a file or a branch.",
                "Color with a text token: secondary, muted.",
            ],
            donts: &["Use a label for paragraphs; use Markdown or prose."],
        },
        Story {
            group: "Content",
            name: "Markdown",
            icon: icons::markdown,
            lead: "Documents and chat: headings, lists, tables, code colored by its language (long blocks fold), and Mermaid diagrams drawn as pictures.",
            api: "kit::widgets::DocPopup",
            refs: &["D-259", "D-316", "D-384", "D-385", "D-471"],
            knobs: &[
                Knob::Choice("Mode", &["Document", "Chat"], 0),
                Knob::Toggle("Dense", false),
                Knob::Radio(
                    "Content",
                    &["Prose", "Code in three languages", "Diagrams", "All of it"],
                    0,
                ),
            ],
            play: Some(play_markdown),
            code: code_markdown,
            gallery: None,
            dos: &[
                "Use document mode for a file's preview; chat mode in messages.",
                "Tag code fences with their language so they're colored.",
            ],
            donts: &[
                "Rebuild it on every token of a stream: `set_markdown` replaces the text in place.",
            ],
        },
        // ── Feedback
        Story {
            group: "Feedback",
            name: "Progress",
            icon: icons::queued,
            lead: "Things that say work is going on: a spinner for something short, shimmering text for live work with a name.",
            api: "kit::widgets::Spinner, Shimmer",
            refs: &[],
            knobs: &[
                Knob::Choice("Kind", &["Spinner", "Shimmer", "Both"], 2),
                Knob::Text("Text", "Running cargo check…"),
            ],
            play: Some(play_progress),
            code: code_progress,
            gallery: Some(progress),
            dos: &[
                "Say what's happening: \"Indexing…\", not just a spinner.",
                "Show progress only for work that takes long enough to notice (a few hundred ms).",
            ],
            donts: &["Leave a spinner up after the work has failed: say what went wrong."],
        },
        Story {
            group: "Feedback",
            name: "Waveform",
            icon: icons::microphone,
            lead: "What a microphone hears, as it hears it: a bar a moment, as tall as it was loud, moving left at a steady pace, with the time so far. Quiet is a row of moving dots, so it's clear it's listening.",
            api: "kit::widgets::Waveform",
            refs: &["D-1798490788"],
            knobs: &[
                Knob::Choice("Sound", &["Speech", "Quiet"], 0),
                Knob::Choice("State", &["Live", "Finished"], 0),
                Knob::Choice("Width", &["240", "400"], 1),
            ],
            play: Some(play_waveform),
            code: code_waveform,
            gallery: None,
            dos: &[
                "Show it for as long as the microphone is on, and only then.",
                "Finish it when the recording ends and there's still work to do on it: it holds still, dimmed.",
            ],
            donts: &["Animate it from anything but what's heard: it's how someone knows they are."],
        },
        Story {
            group: "Feedback",
            name: "Progress bar",
            icon: icons::general_scroll_down,
            lead: "How far along work is, or that it's going on at all. Flat, or Material 3's wavy bar, whose filled part is a traveling wave; determinate (a value) or indeterminate (segments sweeping across).",
            api: "kit::widgets::ProgressBar",
            refs: &["D-406"],
            knobs: &[
                Knob::Choice("Style", &["Flat", "Wavy"], 1),
                Knob::Choice("Mode", &["Determinate", "Indeterminate"], 0),
                Knob::Choice("Value", &["0%", "10%", "40%", "75%", "100%"], 2),
                Knob::Choice("Width", &["240", "400"], 1),
            ],
            play: Some(play_progress_bar),
            code: code_progress_bar,
            gallery: Some(progress_bars),
            dos: &[
                "Show a value when you know one (files indexed of all, tests run of all); go indeterminate only when you can't.",
                "Use the wavy bar where progress is the point of the view (a long build, a download); the flat one in dense places (a status bar, a row).",
                "Say what's in progress beside the bar.",
            ],
            donts: &[
                "Let a determinate bar go backwards: start a new bar for a new phase.",
                "Show a bar for work that finishes before anyone would see it.",
            ],
        },
        Story {
            group: "Feedback",
            name: "Fade in",
            icon: icons::arrow_up,
            lead: "A row rising into place as it fades in: new log rows, messages, notifications arriving.",
            api: "kit::widgets::FadeIn",
            refs: &[],
            knobs: &[Knob::Text("Text", "A new row, rising into place")],
            play: Some(play_fade),
            code: code_fade,
            gallery: None,
            dos: &["Use it for things that arrive while someone watches."],
            donts: &["Animate what was already there when the view opened."],
        },
        Story {
            group: "Feedback",
            name: "Toasts",
            icon: icons::tool_window_notifications,
            lead: "News that arrives while you work: stacked at the bottom right, opening out when hovered, gone after a few seconds or a swipe.",
            api: "kit::widgets::Toaster, Toast",
            refs: &["D-1085", "D-1086"],
            knobs: &[
                Knob::Choice("Level", &["Info", "Warning", "Error"], 0),
                Knob::Text("Title", "Pushed 3 commits to origin/main"),
                Knob::Text("Text", "main is up to date with origin."),
                Knob::Toggle("Links", false),
            ],
            play: Some(play_toasts),
            code: code_toasts,
            gallery: Some(toasts),
            dos: &[
                "Keep the title to what happened, in a few words; the details go in the text.",
                "Keep every toast somewhere it can be read again (OxIDE's Notifications window).",
                "Give a link for the one thing someone is likely to do next.",
            ],
            donts: &[
                "Ask a question in a toast: it goes on its own.",
                "Show one for what someone just did and can already see.",
            ],
        },
        // ── Overlays
        Story {
            group: "Overlays",
            name: "Popups and menus",
            icon: icons::more_vertical,
            lead: "Things that float above the window: a context menu, a popup list (completion, branches), a tooltip, a dialog.",
            api: "kit::widgets::ContextMenu, PopupList, Tooltip, Dialog",
            refs: &["D-057"],
            knobs: &[
                Knob::Choice("Show", &["Menu", "List", "Tooltip"], 0),
                Knob::Toggle("Menu footer", false),
                Knob::Toggle("Picker (ticking)", false),
                Knob::Text("Tooltip", "Run 'All Tests'  ⌃R"),
            ],
            play: Some(play_popups),
            code: code_popups,
            gallery: Some(popups),
            dos: &[
                "Put the action's shortcut on its menu row.",
                "Close a popup on Escape and on a click elsewhere.",
                "Mark destructive menu items as danger, and put them last.",
            ],
            donts: &[
                "Use a dialog where an undo would do.",
                "Show a tooltip that only repeats a button's title.",
            ],
        },
    ]
}

// ── Button ─────────────────────────────────────────────────────────────

fn play_glass(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let scene = SCENES[k.pick("Over")].1;
    let over = tree.add_child(at, Scenery::new(scene, 150.0));
    play_button(tree, over, k, cx);
}

/// What a glass button is shown over: a caption, and the scene.
const SCENES: [(&str, Scene); 4] = [
    ("Over a picture: every edge its own color", Scene::Picture),
    (
        "Beside one: the top edge takes its color, the rest is plain",
        Scene::Beside,
    ),
    (
        "Over gray stripes: frosted, and brighter where they are",
        Scene::Stripes,
    ),
    ("Over a plain surface: only its rim", Scene::Plain),
];

fn glass_buttons(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "The usual shape: 6 px corners");
    let over = tree.add_child(b, Scenery::new(Scene::Picture, 110.0));
    button_row(tree, over, cx, "Plain", |b| b);
    tree.add_child(over, Button::new("Default").default_button());
    for (caption, scene) in SCENES {
        let b = section(tree, doc, caption);
        let over = tree.add_child(b, Scenery::new(scene, 110.0));
        button_row(tree, over, cx, "Capsule", Button::capsule);
        let r = cx.requests.clone();
        tree.add_child(
            over,
            Button::new("Default")
                .default_button()
                .capsule()
                .on_click(move |_| log(&r, "Capsule, Default: clicked")),
        );
    }
}

fn play_button(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let title = k.text("Title").to_string();
    let t = title.clone();
    let split = k.on("Split (menu)");
    let mut b = Button::new(title).on_click(move |_| log(&r, format!("{t}: the action")));
    if k.pick("Kind") == 1 {
        b = b.default_button();
    }
    if k.pick("Size") == 1 {
        b = b.size(ButtonSize::Compact);
    }
    if k.has("Shape") {
        if k.pick("Shape") == 0 {
            b = b.capsule();
        }
    } else if k.on("Outlined") {
        b = b.outlined();
    }
    if split {
        let r = cx.requests.clone();
        let t = k.text("Title").to_string();
        b = b
            .menu_titled("More")
            .menu(move |_| log(&r, format!("{t}: the ▾ (its menu)")));
    }
    if k.on("Icon") {
        b = b.icon(button_icon(split).clone());
    }
    if k.on("Disabled") {
        b.set_enabled(false);
    }
    tree.add_child(at, b.loading(k.on("Loading")));
}

/// A split button's usual icon is its agent's; a plain one's an action's.
fn button_icon(split: bool) -> &'static oxide_render::Icon {
    if split {
        icons::tool_window_agents()
    } else {
        icons::refresh()
    }
}

fn code_button(k: &Knobs) -> String {
    let split = k.on("Split (menu)");
    let mut s = format!("let mut button = Button::new({})", lit(k.text("Title")));
    if k.pick("Kind") == 1 {
        s += "\n    .default_button()";
    }
    if k.pick("Size") == 1 {
        s += "\n    .size(ButtonSize::Compact)";
    }
    if k.has("Shape") {
        if k.pick("Shape") == 0 {
            s += "\n    .capsule()";
        }
    } else if k.on("Outlined") {
        s += "\n    .outlined()";
    }
    if k.on("Icon") {
        s += if split {
            "\n    .icon(icons::tool_window_agents().clone())"
        } else {
            "\n    .icon(icons::refresh().clone())"
        };
    }
    s += "\n    .on_click(|cx| { /* the usual case */ })";
    if split {
        s += "\n    .menu_titled(\"More\")\n    .menu(|cx| { /* show the alternatives under it */ })";
    }
    s += ";";
    if k.on("Disabled") {
        s += "\nbutton.set_enabled(false);";
    }
    let s = s + "\nlet id = tree.add_child(parent, button);";
    if k.on("Loading") {
        s + "\n// Until it's done (it fades back when set false):\ntree.get_mut::<Button>(id).unwrap().set_loading(true);"
    } else {
        s
    }
}

/// A row of a variant: its title, then the same with an icon, disabled,
/// and split; `f` makes the variant from a fresh button.
fn button_row(tree: &mut WidgetTree, at: WidgetId, cx: &Ctx, name: &str, f: fn(Button) -> Button) {
    for (title, icon, enabled, split) in [
        (name, false, true, false),
        ("With icon", true, true, false),
        ("Disabled", false, false, false),
        ("Split", false, true, true),
    ] {
        let r = cx.requests.clone();
        let what = format!("{name}, {title}");
        let w = what.clone();
        let mut b = f(Button::new(title)).on_click(move |_| log(&r, format!("{w}: clicked")));
        if icon {
            b = b.icon(icons::refresh().clone());
        }
        if split {
            let r = cx.requests.clone();
            b = b.menu(move |_| log(&r, format!("{what}: the ▾ (its menu)")));
        }
        b.set_enabled(enabled);
        tree.add_child(at, b);
    }
}

fn buttons(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "Plain: with an icon, disabled, split");
    button_row(tree, b, cx, "Plain", |b| b);
    let b = section(tree, doc, "Default");
    button_row(tree, b, cx, "Default", Button::default_button);
    let b = section(tree, doc, "Outlined: a border, no fill, no hover");
    button_row(tree, b, cx, "Outlined", Button::outlined);
    let b = section(tree, doc, "Compact: 8 px sides, no least width");
    button_row(tree, b, cx, "Compact", |b| b.size(ButtonSize::Compact));
    let b = section(tree, doc, "Compact with one symbol: near square");
    for (title, default) in [("+", false), ("−", false), ("…", false), ("+", true)] {
        let r = cx.requests.clone();
        let mut b1 = Button::new(title)
            .size(ButtonSize::Compact)
            .on_click(move |_| log(&r, format!("{title}: clicked")));
        if default {
            b1 = b1.default_button();
        }
        tree.add_child(b, b1);
    }
    let b = section(tree, doc, "The Agents panel's: outlined, Compact, split");
    let r = cx.requests.clone();
    let m = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("New Session")
            .icon(icons::tool_window_agents().clone())
            .outlined()
            .size(ButtonSize::Compact)
            .menu_titled("Choose the agent")
            .on_click(move |_| log(&r, "New Session: the action"))
            .menu(move |_| log(&m, "New Session: the ▾ (its menu)")),
    );
    let b = section(
        tree,
        doc,
        "Loading: the content fades to a spinner, and it can't be pressed",
    );
    let mut ids = Vec::new();
    for (title, f) in [
        ("Install", (|b| b) as fn(Button) -> Button),
        ("Sign In", Button::default_button),
        ("Refresh", |b: Button| {
            b.outlined()
                .size(ButtonSize::Compact)
                .icon(icons::refresh().clone())
        }),
    ] {
        let r = cx.requests.clone();
        ids.push(tree.add_child(
            b,
            f(Button::new(title)).on_click(move |_| log(&r, format!("{title}: clicked"))),
        ));
    }
    let r = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Toggle Loading")
            .size(ButtonSize::Compact)
            .on_click(move |_| r.borrow_mut().push(Request::Loading(ids.clone()))),
    );
    let b = section(tree, doc, "A dialog's buttons: the default last");
    tree.add_child(b, Button::new("Cancel"));
    tree.add_child(b, Button::new("Apply"));
    tree.add_child(b, Button::new("OK").default_button());
}

fn split_buttons(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "In every variant (click either part)");
    for (title, f) in [
        ("Plain", (|b| b) as fn(Button) -> Button),
        ("Default", Button::default_button),
        ("Outlined", Button::outlined),
        ("Compact", |b: Button| {
            b.outlined().size(ButtonSize::Compact)
        }),
    ] {
        let (r, m) = (cx.requests.clone(), cx.requests.clone());
        tree.add_child(
            b,
            f(Button::new(title))
                .icon(icons::tool_window_agents().clone())
                .on_click(move |_| log(&r, format!("{title}: the action")))
                .menu(move |_| log(&m, format!("{title}: the ▾ (its menu)"))),
        );
    }
}

// ── Link ───────────────────────────────────────────────────────────────

fn play_link(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let text = k.text("Text").to_string();
    let t = text.clone();
    let mut l = Link::new(text);
    if k.on("Icon") {
        l = l.icon(icons::locate());
    }
    if k.on("Focusable") {
        l = l.focusable();
    }
    tree.add_child(at, l.on_click(move |_| log(&r, format!("Link: {t}"))));
}

fn code_link(k: &Knobs) -> String {
    let mut s = format!("Link::new({})", lit(k.text("Text")));
    if k.on("Icon") {
        s += "\n    .icon(icons::locate())";
    }
    if k.on("Focusable") {
        s += "\n    .focusable()";
    }
    s + "\n    .on_click(|cx| { /* go there */ })"
}

fn links(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let r = &cx.requests;
    let b = section(tree, doc, "Plain, and with an icon");
    let r1 = r.clone();
    tree.add_child(
        b,
        Link::new("Open Settings").on_click(move |_| log(&r1, "Link: Open Settings")),
    );
    let r2 = r.clone();
    tree.add_child(
        b,
        Link::new("Show in Project")
            .icon(icons::locate())
            .on_click(move |_| log(&r2, "Link: Show in Project")),
    );
    let b = section(tree, doc, "In an empty state");
    tree.add_child(
        b,
        Label::new("No run configurations.").color(theme::UI_TEXT_MUTED),
    );
    tree.add_child(b, Link::new("Add one"));
}

// ── Avatar ─────────────────────────────────────────────────────────────

/// A picture to stand in for one fetched: a soft diagonal blend.
fn sample_picture() -> oxide_render::Frame {
    let n = 80u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let t = (x + y) as f32 / (2 * n) as f32;
            px.extend_from_slice(&[
                (90.0 + 120.0 * t) as u8,
                (140.0 - 40.0 * t) as u8,
                (210.0 - 60.0 * t) as u8,
                255,
            ]);
        }
    }
    oxide_render::Frame {
        width: n,
        height: n,
        pixels: px.into(),
        dirty: None,
    }
}

fn play_avatar(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _cx: &Ctx) {
    let size: f32 = k.choice("Size").parse().unwrap_or(40.0);
    let mut a = Avatar::new(k.text("Login").to_string(), size);
    if k.on("Picture") {
        a.set_image(sample_picture());
    }
    tree.add_child(at, a);
}

fn code_avatar(k: &Knobs) -> String {
    let mut s = format!(
        "Avatar::new({}, {}.0)",
        lit(k.text("Login")),
        k.choice("Size")
    );
    if k.on("Picture") {
        s +=
            "\n// later, once it's fetched:\ntree.get_mut::<Avatar>(id).unwrap().set_image(frame);";
    }
    s
}

fn avatars(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    let b = section(
        tree,
        doc,
        "Initials until the picture arrives, a color per login",
    );
    for login in ["ann", "bob", "carol", "dave", "erin", "frank"] {
        tree.add_child(b, Avatar::new(login, 40.0));
    }
    let b = section(tree, doc, "With a picture, at 20, 26 and 40 px");
    for size in [20.0, 26.0, 40.0] {
        let mut a = Avatar::new("octocat", size);
        a.set_image(sample_picture());
        tree.add_child(b, a);
    }
}

// ── Disclosure ─────────────────────────────────────────────────────────

fn play_disclosure(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(sized(420.0, 28.0)));
    let r = cx.requests.clone();
    let title = k.text("Title").to_string();
    let t = title.clone();
    tree.add_child(
        holder,
        Disclosure::new(title, k.on("Open"))
            .detail(k.text("Detail"))
            .placeholder(k.text("Placeholder"))
            .on_toggle(move |_, open| {
                log(
                    &r,
                    format!("{}: {}", t, if open { "opened" } else { "closed" }),
                )
            }),
    );
}

fn code_disclosure(k: &Knobs) -> String {
    format!(
        "// Declarative: a section of an accordion, its content while open.\n\
         let open = cx.state(|| {});\n\
         view::disclosure_section(\n    \
             Some(\"Reorder step\".into()), // a grip, in a reorder_stack\n    \
             view::disclosure({}, open)\n        \
                 .detail({})\n        \
                 .placeholder({}),\n    \
             vec![icon_button(icons::general_delete(), \"Remove Step\").on_click(remove).boxed()],\n    \
             open.get().then(|| fields.boxed()),\n    \
             FORM_W,\n\
         )",
        k.on("Open"),
        lit(k.text("Title")),
        lit(k.text("Detail")),
        lit(k.text("Placeholder")),
    )
}

fn disclosures(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    let b = section(tree, doc, "An accordion: each section opens on its own");
    let col = tree.add_child(b, Panel::new(column(6.0)));
    for (title, detail, open) in [
        ("Build", "make release", false),
        (
            "Sign the app",
            "codesign --sign \"My ID\" dist/App.app",
            true,
        ),
        (
            "Notarize",
            "Off · xcrun notarytool submit dist/App.zip",
            false,
        ),
    ] {
        let holder = tree.add_child(col, Panel::new(sized(420.0, 28.0)));
        tree.add_child(holder, Disclosure::new(title, open).detail(detail));
        if open {
            tree.add_child(
                col,
                Label::new("Its fields show here while it's open.").color(theme::UI_TEXT_SECONDARY),
            );
        }
    }
    let b = section(tree, doc, "Untitled: the placeholder, muted");
    let holder = tree.add_child(b, Panel::new(sized(420.0, 28.0)));
    tree.add_child(
        holder,
        Disclosure::new("", true)
            .placeholder("Unnamed step")
            .detail("A program and its arguments"),
    );
}

// ── Reorder by dragging ────────────────────────────────────────────────

fn play_reorder(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let names: Vec<String> = [k.text("First item"), "Sign", "Package", "Check"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let shown = names.clone();
    let stack = tree.add_child(
        at,
        ReorderStack::new(6.0)
            .on_move(move |from, to| log(&r, format!("{} moved from {from} to {to}", shown[from]))),
    );
    for name in names {
        let mut st = row(8.0);
        st.size = Size {
            width: Dimension::length(320.0),
            height: Dimension::length(32.0),
        };
        st.padding = pad(4.0, 8.0, 4.0, 4.0);
        let item = tree.add_child(
            stack,
            Panel::new(st).background(theme::FILL_CONTROL).rounded(6.0),
        );
        tree.add_child(item, DragHandle::new(format!("Reorder {name}")));
        tree.add_child(item, Label::new(name));
    }
}

fn code_reorder(k: &Knobs) -> String {
    format!(
        "// Declarative: the owner moves its items on a drop.\n\
         view::reorder_stack(\n    \
             items.iter().map(|i| hstack![drag_handle(format!(\"Reorder {{}}\", i.name)), label(&i.name)].boxed()).collect::<Vec<_>>(),\n    \
             6.0,\n    \
             move |from, to| {{ let i = items.remove(from); items.insert(to, i); }},\n\
         ) // {}",
        lit(k.text("First item"))
    )
}

// ── Sidebar item ───────────────────────────────────────────────────────

fn play_nav_item(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(sized(232.0, 28.0)));
    let r = cx.requests.clone();
    let title = k.text("Title").to_string();
    let t = title.clone();
    let mut item = NavItem::new(&title, icons::general_right(), move |_| {
        log(&r, format!("Sidebar item: {t}"))
    });
    item.set_selected(k.on("Selected"));
    tree.add_child(holder, item);
}

fn code_nav_item(k: &Knobs) -> String {
    let mut s = format!(
        "let item = tree.add_child(\n    list,\n    NavItem::new({}, icons::general_right(), |cx| {{ /* show it */ }}),\n);",
        lit(k.text("Title"))
    );
    if k.on("Selected") {
        s += "\n// The page shown:\ntree.get_mut::<NavItem>(item).unwrap().set_selected(true);";
    }
    s
}

fn nav_items(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "A list, one page shown");
    let mut list = column(1.0);
    list.size.width = Dimension::length(232.0);
    let list = tree.add_child(b, Panel::new(list));
    for (i, (title, icon)) in [
        ("OxIDE documentation", icons::help()),
        ("Getting started", icons::general_right()),
        ("The editor", icons::doc_edit()),
        ("Find and replace", icons::tool_window_find()),
    ]
    .into_iter()
    .enumerate()
    {
        let r = cx.requests.clone();
        let mut item = NavItem::new(title, icon, move |_| {
            log(&r, format!("Sidebar item: {title}"))
        });
        item.set_selected(i == 2);
        tree.add_child(list, item);
    }
}

// ── Prose ──────────────────────────────────────────────────────────────

fn play_prose(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _cx: &Ctx) {
    let size = if k.choice("Size") == "Lead" {
        15.0
    } else {
        13.0
    };
    let mut holder = column(0.0);
    holder.size.width = Dimension::length(420.0);
    let holder = tree.add_child(at, Panel::new(holder));
    let mut p = Prose::new(k.text("Text")).size(size);
    if size > 13.0 {
        p = p.color(theme::UI_TEXT_SECONDARY);
    }
    tree.add_child(holder, p);
}

fn code_prose(k: &Knobs) -> String {
    let mut s = format!("Prose::new({})", lit(k.text("Text")));
    if k.choice("Size") == "Lead" {
        s += "\n    .size(15.0)\n    .color(theme::UI_TEXT_SECONDARY)\n    .max_width(720.0)";
    }
    s
}

fn proses(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    let b = section(tree, doc, "A lead and a note");
    let mut col = column(10.0);
    col.size.width = Dimension::length(460.0);
    let col = tree.add_child(b, Panel::new(col));
    tree.add_child(
        col,
        Prose::new("What OxIDE is, how this documentation is organized, and how to search it.")
            .size(15.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(
        col,
        Prose::new("Settings live in `settings.toml`; a project's own values override them.")
            .color(theme::UI_TEXT_LABEL),
    );
}

// ── Icon bar ───────────────────────────────────────────────────────────

fn icon_set() -> Vec<(oxide_render::Icon, String)> {
    vec![
        (icons::run_run().clone(), "Run".to_string()),
        (icons::run_debug().clone(), "Debug".to_string()),
        (icons::run_stop().clone(), "Stop".to_string()),
        (icons::refresh().clone(), "Refresh".to_string()),
        (icons::general_settings().clone(), "Settings".to_string()),
    ]
}

fn play_icon_bar(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let mut bar =
        IconBar::new(icon_set()).on_click(move |_, i| log(&r, format!("Icon bar: button {i}")));
    if k.on("Groups") {
        bar = bar.groups(&[2, 1, 2]);
    }
    if k.pick("Orientation") == 1 {
        bar = bar.vertical();
    }
    if k.pick("Hover") == 1 {
        bar = bar.small_hover();
    }
    bar.set_on(1, k.on("Debug on"));
    bar.set_enabled(2, !k.on("Stop disabled"));
    tree.add_child(at, bar);
}

fn code_icon_bar(k: &Knobs) -> String {
    let mut s = String::from(
        "let mut bar = IconBar::new(vec![\n    (icons::run_run().clone(), \"Run\".into()),\n    (icons::run_debug().clone(), \"Debug\".into()),\n    (icons::run_stop().clone(), \"Stop\".into()),\n    (icons::refresh().clone(), \"Refresh\".into()),\n    (icons::general_settings().clone(), \"Settings\".into()),\n])",
    );
    if k.on("Groups") {
        s += "\n.groups(&[2, 1, 2])";
    }
    if k.pick("Orientation") == 1 {
        s += "\n.vertical()";
    }
    if k.pick("Hover") == 1 {
        s += "\n.small_hover()";
    }
    s += "\n.on_click(|cx, i| { /* button i */ });";
    if k.on("Debug on") {
        s += "\nbar.set_on(1, true);";
    }
    if k.on("Stop disabled") {
        s += "\nbar.set_enabled(2, false);";
    }
    s
}

fn icon_bars(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(
        tree,
        doc,
        "Horizontal, in groups (2 + 1 + 2), Debug on, Stop disabled",
    );
    let r1 = cx.requests.clone();
    let mut bar = IconBar::new(icon_set())
        .groups(&[2, 1, 2])
        .on_click(move |_, i| log(&r1, format!("Icon bar: button {i}")));
    bar.set_on(1, true);
    bar.set_enabled(2, false);
    tree.add_child(b, bar);
    let b = section(tree, doc, "Vertical");
    let r2 = cx.requests.clone();
    tree.add_child(
        b,
        IconBar::new(icon_set())
            .vertical()
            .on_click(move |_, i| log(&r2, format!("Vertical icon bar: button {i}"))),
    );
    let b = section(
        tree,
        doc,
        "Small hover: a 20 px fill on the 26 px button (a Git log's side toolbar)",
    );
    let r3 = cx.requests.clone();
    let mut bar = IconBar::new(icon_set())
        .small_hover()
        .on_click(move |_, i| log(&r3, format!("Small-hover icon bar: button {i}")));
    bar.set_on(1, true);
    tree.add_child(b, bar);
    let b = section(
        tree,
        doc,
        "A round close button: hover_icon swaps in the circled icon (a find bar's Close)",
    );
    let r4 = cx.requests.clone();
    tree.add_child(
        b,
        IconBar::new(vec![(icons::close_small().clone(), "Close".into())])
            .hover_icon(0, icons::close_small_hovered().clone())
            .on_click(move |_, _| log(&r4, "Close".to_string())),
    );
}

// ── Toggle ─────────────────────────────────────────────────────────────

fn play_toggle(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let title = k.text("Title").to_string();
    let t = title.clone();
    tree.add_child(
        at,
        Toggle::new(title, k.on("On")).on_change(move |_, on| log(&r, format!("{t}: {on}"))),
    );
}

fn code_toggle(k: &Knobs) -> String {
    format!(
        "Toggle::new({}, {})\n    .on_change(|cx, on| {{ /* apply it */ }})",
        lit(k.text("Title")),
        k.on("On")
    )
}

fn toggles(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "Off and on");
    for (title, on) in [("Show line numbers", false), ("Soft-wrap", true)] {
        let r = cx.requests.clone();
        tree.add_child(
            b,
            Toggle::new(title, on).on_change(move |_, on| log(&r, format!("{title}: {on}"))),
        );
    }
    let b = section(tree, doc, "A group, in a column");
    let col = tree.add_child(b, Panel::new(column(10.0)));
    for (title, on) in [
        ("Show whitespace", false),
        ("Show indent guides", true),
        ("Show method separators", true),
    ] {
        tree.add_child(col, Toggle::new(title, on));
    }
}

// ── Radio group ────────────────────────────────────────────────────────

const RADIO_OPTIONS: [&str; 4] = [
    "Whole file",
    "Changed lines only",
    "Selection",
    "Nothing; ask each time",
];

fn play_radio(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let n = k.pick("Options") + 2;
    let options: Vec<String> = RADIO_OPTIONS[..n].iter().map(|s| s.to_string()).collect();
    let r = cx.requests.clone();
    let mut g = RadioGroup::new(options, 0)
        .labeled("Reformat")
        .on_change(move |_, i| log(&r, format!("Radio: {}", RADIO_OPTIONS[i])));
    if k.pick("Layout") == 1 {
        g = g.horizontal();
    }
    tree.add_child(at, g);
}

fn code_radio(k: &Knobs) -> String {
    let n = k.pick("Options") + 2;
    let options = RADIO_OPTIONS[..n]
        .iter()
        .map(|s| format!("    {}.into(),", lit(s)))
        .collect::<Vec<_>>()
        .join("\n");
    let mut s = format!(
        "RadioGroup::new(\n    vec![\n    {}\n    ],\n    0,\n)\n.labeled(\"Reformat\")",
        options.replace("\n", "\n    ")
    );
    if k.pick("Layout") == 1 {
        s += "\n.horizontal()";
    }
    s + "\n.on_change(|cx, i| { /* option i */ })"
}

fn radios(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let b = section(tree, doc, "Stacked, with a label above");
    let f = tree.add_child(b, Panel::new(column(8.0)));
    tree.add_child(
        f,
        Label::new("Reformat on save")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(
        f,
        RadioGroup::new(
            RADIO_OPTIONS[..3].iter().map(|s| s.to_string()).collect(),
            1,
        )
        .labeled("Reformat on save"),
    );
    let b = section(tree, doc, "Side by side (short titles)");
    tree.add_child(
        b,
        RadioGroup::new(vec!["Spaces".into(), "Tabs".into()], 0)
            .labeled("Indent with")
            .horizontal(),
    );
}

// ── Segmented control ──────────────────────────────────────────────────

const SEGMENTS: [&[&str]; 3] = [
    &["Whole Session", "Last Turn"],
    &["Editor", "Both", "Preview"],
    &["Day", "Week", "Month", "Year"],
];

fn play_segmented(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let options: Vec<String> = SEGMENTS[k.pick("Options")]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let per = if k.pick("Width") == 0 { 84.0 } else { 120.0 };
    let holder = tree.add_child(at, Panel::new(sized(per * options.len() as f32, 28.0)));
    let r = cx.requests.clone();
    let names = options.clone();
    tree.add_child(
        holder,
        SegmentedControl::new(options, 0)
            .on_change(move |_, i| log(&r, format!("Segmented: {}", names[i]))),
    );
}

fn code_segmented(k: &Knobs) -> String {
    let options = SEGMENTS[k.pick("Options")]
        .iter()
        .map(|s| format!("{}.into()", lit(s)))
        .collect::<Vec<_>>()
        .join(", ");
    let per = if k.pick("Width") == 0 { 84 } else { 120 };
    let n = SEGMENTS[k.pick("Options")].len();
    format!(
        "// It fills its parent's width: give it a box.\nlet holder = tree.add_child(parent, Panel::new(sized({}.0, 28.0)));\ntree.add_child(\n    holder,\n    SegmentedControl::new(vec![{options}], 0)\n        .on_change(|cx, i| {{ /* option i */ }}),\n);",
        per * n
    )
}

fn segmented(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    for (caption, options) in [
        ("Two options", vec!["Whole Session", "Last Turn"]),
        ("Three options", vec!["Editor", "Both", "Preview"]),
    ] {
        let b = section(tree, doc, caption);
        let r = cx.requests.clone();
        let names: Vec<String> = options.iter().map(|s| s.to_string()).collect();
        let n2 = names.clone();
        let holder = tree.add_child(b, Panel::new(sized(120.0 * names.len() as f32, 28.0)));
        tree.add_child(
            holder,
            SegmentedControl::new(names, 0)
                .on_change(move |_, i| log(&r, format!("Segmented: {}", n2[i]))),
        );
    }
}

// ── Pop-up button ──────────────────────────────────────────────────────

fn profiles() -> Vec<String> {
    vec!["Debug".to_string(), "Release".into(), "Profile".into()]
}

/// Some installed fonts, for a font picker (D-1143).
fn families() -> Vec<String> {
    oxide_render::font_families()
        .iter()
        .filter(|f| !f.starts_with('.'))
        .take(40)
        .cloned()
        .collect()
}

fn play_popup_button(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let options = if k.on("Fonts") {
        families()
    } else {
        profiles()
    };
    let names = options.clone();
    let mut p = PopUpButton::new(options.clone(), 0)
        .on_change(move |_, i| log(&r, format!("Pop-up: {}", names[i])));
    if k.on("Fonts") {
        // Each font's row in the list drawn in it.
        p = p.fonts(options.into_iter().map(Some).collect());
    }
    match k.pick("Style") {
        1 => p = p.flat(),
        2 => p = p.text_hover(),
        _ => {}
    }
    if k.pick("Size") == 1 {
        p = p.small();
    }
    if k.on("Chevron") {
        p = p.chevron();
    }
    if k.on("Icon") {
        p.set_icon(Some(icons::run_run().clone()));
    }
    tree.add_child(at, p);
}

fn code_popup_button(k: &Knobs) -> String {
    let mut s = String::from(
        "let mut popup = PopUpButton::new(\n    vec![\"Debug\".into(), \"Release\".into(), \"Profile\".into()],\n    0,\n)",
    );
    match k.pick("Style") {
        1 => s += "\n.flat()",
        // Lit by its text alone, no tint (D-436).
        2 => s += "\n.text_hover()",
        _ => {}
    }
    if k.pick("Size") == 1 {
        s += "\n.small()";
    }
    if k.on("Chevron") {
        s += "\n.chevron()";
    }
    if k.on("Fonts") {
        s += "\n// Each option's row in its own font (family names).\n.fonts(families.iter().cloned().map(Some).collect())";
    }
    s += "\n.on_change(|cx, i| { /* option i */ });";
    if k.on("Icon") {
        s += "\npopup.set_icon(Some(icons::run_run().clone()));";
    }
    s
}

fn popup_buttons(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "Framed, flat with a chevron, with an icon");
    let r1 = cx.requests.clone();
    tree.add_child(
        b,
        PopUpButton::new(profiles(), 0).on_change(move |_, i| log(&r1, format!("Pop-up: {i}"))),
    );
    let r2 = cx.requests.clone();
    tree.add_child(
        b,
        PopUpButton::new(profiles(), 1)
            .flat()
            .chevron()
            .on_change(move |_, i| log(&r2, format!("Flat pop-up: {i}"))),
    );
    let mut with_icon = PopUpButton::new(profiles(), 2).chevron();
    with_icon.set_icon(Some(icons::run_run().clone()));
    tree.add_child(b, with_icon);
    let b = section(tree, doc, "Small (a toolbar's)");
    tree.add_child(b, PopUpButton::new(profiles(), 0).small());
}

// ── Colour picker ──────────────────────────────────────────────────────

fn play_color_picker(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    use oxide_ui::color::Rgba;
    let r = cx.requests.clone();
    let start = Rgba::from_hex("#3771e1cc").unwrap();
    if k.pick("Shown as") == 1 {
        ColorPicker::build(tree, at, start, move |_, c| {
            log(&r, format!("Color: {}", c.to_hex()))
        });
    } else {
        tree.add_child(
            at,
            ColorWell::new(start)
                .size(28.0)
                .labeled("Accent")
                .on_change(move |_, c| log(&r, format!("Color: {}", c.to_hex()))),
        );
    }
}

fn code_color_picker(k: &Knobs) -> String {
    if k.pick("Shown as") == 1 {
        "ColorPicker::build(tree, parent, Rgba::from_hex(\"#3771e1cc\").unwrap(),\n    |cx, color| { /* color.to_hex() */ });".into()
    } else {
        "ColorWell::new(Rgba::from_hex(\"#3771e1cc\").unwrap())\n.size(28.0)\n.labeled(\"Accent\")\n.on_change(|cx, color| { /* color */ });".into()
    }
}

fn color_pickers(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    use oxide_ui::color::Rgba;
    let b = section(tree, doc, "Color wells: opaque, see-through");
    tree.add_child(b, ColorWell::new(Rgba::from_hex("#e5534b").unwrap()));
    tree.add_child(b, ColorWell::new(Rgba::from_hex("#57965c80").unwrap()));
}

// ── Number field ───────────────────────────────────────────────────────

fn number_field(k: &Knobs) -> TextField {
    let integer = k.pick("Kind") == 1;
    let mut f = TextField::number(
        if integer { 3.0 } else { 0.5 },
        if integer { 1.0 } else { 0.1 },
    )
    .width(96.0);
    if integer {
        f = f.integer();
    }
    if k.pick("Range") == 1 {
        f = f.range(0.0, 1.0);
    }
    if k.pick("Size") == 1 {
        f = f.small();
    }
    f
}

fn play_number_field(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    tree.add_child(
        at,
        number_field(k).on_change(move |_, t| log(&r, format!("Number: {t}"))),
    );
}

fn code_number_field(k: &Knobs) -> String {
    let integer = k.pick("Kind") == 1;
    let mut s = if integer {
        "TextField::number(3.0, 1.0)\n.width(96.0)\n.integer()".to_string()
    } else {
        "TextField::number(0.5, 0.1)\n.width(96.0)".to_string()
    };
    if k.pick("Range") == 1 {
        s += "\n.range(0.0, 1.0)";
    }
    if k.pick("Size") == 1 {
        s += "\n.small()";
    }
    s += "\n.on_change(|cx, text| { /* the number as text */ });";
    s
}

fn number_fields(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    let b = section(tree, doc, "Decimal, integer, small");
    tree.add_child(b, TextField::number(0.25, 0.05).width(96.0).range(0.0, 1.0));
    tree.add_child(b, TextField::number(4.0, 1.0).width(96.0).integer());
    tree.add_child(b, TextField::number(1.5, 0.1).small().width(76.0));
}

// ── Slider ─────────────────────────────────────────────────────────────

fn play_slider(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let mut s = Slider::new(100.0, 900.0, 400.0)
        .width(k.choice("Width").parse().unwrap_or(160.0))
        .labeled("Weight")
        .on_change(move |_, v| log(&r, format!("Slider: {v:.0}")));
    if k.pick("Steps") == 1 {
        s = s.step(100.0);
    }
    tree.add_child(at, s);
}

fn code_slider(k: &Knobs) -> String {
    let mut s = format!(
        "Slider::new(100.0, 900.0, 400.0)\n.width({})\n.labeled(\"Weight\")",
        k.choice("Width")
    );
    if k.pick("Steps") == 1 {
        s += "\n.step(100.0)";
    }
    s += "\n.on_change(|cx, value| { /* value */ });";
    s
}

fn sliders(tree: &mut WidgetTree, doc: WidgetId, _cx: &Ctx) {
    let b = section(tree, doc, "Continuous, and in steps");
    tree.add_child(b, Slider::new(0.0, 1.0, 0.3).labeled("Amount"));
    tree.add_child(
        b,
        Slider::new(100.0, 900.0, 700.0)
            .step(100.0)
            .labeled("Weight"),
    );
}

// ── Text field ─────────────────────────────────────────────────────────

fn field_width(k: &Knobs) -> f32 {
    k.choice("Width").parse().unwrap_or(220.0)
}

fn play_text_field(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let mut f = TextField::new(k.text("Placeholder")).width(field_width(k));
    if k.pick("Overflow") == 1 {
        f = f.max_lines(k.choice("Most lines").parse().unwrap_or(3));
    }
    if k.pick("Size") == 1 {
        f = f.small();
    }
    if k.pick("Look") == 1 {
        f = f.dark();
    }
    f.set_text(k.text("Value"));
    tree.add_child(at, f.on_change(move |_, t| log(&r, format!("Text: {t}"))));
}

fn code_text_field(k: &Knobs) -> String {
    let grow = if k.pick("Overflow") == 1 {
        format!(
            "\n    // Wrap, and grow a line at a time up to {}; then scroll.\n    .max_lines({})",
            k.choice("Most lines"),
            k.choice("Most lines")
        )
    } else {
        String::new()
    };
    let looks = variants(k);
    let mut s = format!(
        "let mut field = TextField::new({})\n    .width({}.0){grow}{looks}\n    .on_change(|cx, text| {{ /* … */ }});",
        lit(k.text("Placeholder")),
        k.choice("Width")
    );
    if !k.text("Value").is_empty() {
        s += &format!("\nfield.set_text({});", lit(k.text("Value")));
    }
    s
}

/// The size and look knobs' builder calls, for the code.
fn variants(k: &Knobs) -> String {
    let mut s = String::new();
    if k.pick("Size") == 1 {
        s += "\n    .small()";
    }
    if k.pick("Look") == 1 {
        s += "\n    .dark()";
    }
    s
}

fn text_fields(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(
        tree,
        doc,
        "Empty, filled, narrow (click one: the focus border eases in)",
    );
    let r1 = cx.requests.clone();
    tree.add_child(
        b,
        TextField::new("Placeholder")
            .width(220.0)
            .on_change(move |_, t| log(&r1, format!("Text: {t}"))),
    );
    let mut filled = TextField::new("Name").width(220.0);
    filled.set_text("oxide-ui");
    tree.add_child(b, filled);
    tree.add_child(b, TextField::new("Port").width(120.0));
    let b = section(
        tree,
        doc,
        "Secure: a password, shown as stars, never copied (TextField::secure)",
    );
    let mut secret = TextField::new("Password").width(220.0).secure();
    secret.set_text("hunter2");
    tree.add_child(b, secret);
    let b = section(tree, doc, "Small, dark, and both");
    tree.add_child(b, TextField::new("Small").width(160.0).small());
    tree.add_child(b, TextField::new("Dark").width(160.0).dark());
    tree.add_child(
        b,
        TextField::new("Small and dark").width(160.0).small().dark(),
    );
    let b = section(
        tree,
        doc,
        "Longer than the field: scrolls sideways (click in and move the caret), or wraps and grows",
    );
    let mut long = TextField::new("Path").width(220.0);
    long.set_text("~/Development/oxide/crates/oxide-ui/src/kit/widgets/text_field.rs");
    tree.add_child(b, long);
    let mut grow = TextField::new("Message").width(320.0).max_lines(4);
    grow.set_text("A multiline field wraps its text and grows a line at a time as you type, up to its most lines; past that it scrolls.");
    tree.add_child(b, grow);
    let b = section(tree, doc, "With a label");
    let f = tree.add_child(b, Panel::new(column(6.0)));
    tree.add_child(
        f,
        Label::new("Working directory")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    let mut dir = TextField::new("$PROJECT_DIR$").width(320.0);
    dir.set_text("~/Development/oxide");
    tree.add_child(f, dir);
}

// ── Search field ───────────────────────────────────────────────────────

/// Room for a search field that may grow (a multi-line one).
fn growing(w: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

fn play_search(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(growing(420.0)));
    let (r1, r2) = (cx.requests.clone(), cx.requests.clone());
    let mut f = SearchField::new(k.text("Placeholder"))
        .on_change(move |_, t| log(&r1, format!("Search: {t}")))
        .on_toggle(move |_, i, on| log(&r2, format!("Search toggle {i}: {on}")));
    if k.on("Options") {
        f = f
            .toggle(icons::inline_match_case().clone(), "Match Case", false)
            .toggle(icons::inline_words().clone(), "Words", false)
            .toggle(icons::inline_regex().clone(), "Regex", true);
    }
    if k.on("Multi-line") {
        f = f.multiline();
    }
    if k.on("Bare") {
        f = f.bare();
    }
    if k.pick("Size") == 1 {
        f = f.small();
    }
    if k.pick("Look") == 1 {
        f = f.dark();
    }
    tree.add_child(holder, f);
}

fn code_search(k: &Knobs) -> String {
    let mut s = format!("SearchField::new({})", lit(k.text("Placeholder")));
    if k.on("Options") {
        s += "\n    .toggle(icons::inline_match_case().clone(), \"Match Case\", false)\n    .toggle(icons::inline_words().clone(), \"Words\", false)\n    .toggle(icons::inline_regex().clone(), \"Regex\", true)";
    }
    if k.on("Multi-line") {
        s += "\n    .multiline()";
    }
    if k.on("Bare") {
        s += "\n    .bare()";
    }
    s += &variants(k);
    s + "\n    .on_change(|cx, text| { /* filter */ })"
        + if k.on("Options") {
            "\n    .on_toggle(|cx, i, on| { /* option i */ })"
        } else {
            ""
        }
}

fn search_fields(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "With toggles (Find in Files')");
    let (r1, r2) = (cx.requests.clone(), cx.requests.clone());
    let holder = tree.add_child(b, Panel::new(sized(420.0, 34.0)));
    tree.add_child(
        holder,
        SearchField::new("Search")
            .toggle(icons::inline_match_case().clone(), "Match Case", false)
            .toggle(icons::inline_words().clone(), "Words", false)
            .toggle(icons::inline_regex().clone(), "Regex", true)
            .on_change(move |_, t| log(&r1, format!("Search: {t}")))
            .on_toggle(move |_, i, on| log(&r2, format!("Search toggle {i}: {on}"))),
    );
    let b = section(
        tree,
        doc,
        "Multi-line, with recent searches (the find bar's)",
    );
    let holder = tree.add_child(b, Panel::new(growing(420.0)));
    let mut multi = SearchField::new("Search")
        .multiline()
        .leading(icons::inline_search_history().clone(), |_, _| {})
        .toggle(icons::inline_match_case().clone(), "Match Case", false)
        .toggle(icons::inline_words().clone(), "Words", false)
        .toggle(icons::inline_regex().clone(), "Regex", false);
    multi.set_text("fn main() {\n    println!");
    tree.add_child(holder, multi);
    let b = section(tree, doc, "Bare (a popup's)");
    let holder = tree.add_child(b, Panel::new(sized(420.0, 34.0)));
    tree.add_child(holder, SearchField::new("Type to filter").bare());
    let b = section(tree, doc, "Small and dark (a filter above a pane's list)");
    let holder = tree.add_child(b, Panel::new(sized(420.0, 34.0)));
    tree.add_child(holder, SearchField::new("Branch or tag").small().dark());
}

// ── Tabs ───────────────────────────────────────────────────────────────

fn tab_items(count: usize, states: bool) -> Vec<TabItem> {
    let tab = |title: &str| TabItem {
        title: title.into(),
        icon: Some(icons::for_file(title).clone()),
        ..Default::default()
    };
    let mut items = vec![
        tab("package.json"),
        TabItem {
            modified: states,
            ..tab("settings.toml")
        },
        TabItem {
            working: states,
            ..tab("config.yaml")
        },
        TabItem {
            needs_input: states,
            ..tab("README.md")
        },
        TabItem {
            color: states.then(|| theme::ERROR_TEXT.into()),
            ..tab("broken.json")
        },
        tab("a_rather_long_file_name.txt"),
    ];
    items.truncate(count);
    items
}

fn tab_bar(
    tree: &mut WidgetTree,
    parent: WidgetId,
    r: &Requests,
    small: bool,
    always_close: bool,
    items: Vec<TabItem>,
) -> WidgetId {
    let holder = tree.add_child(parent, Panel::new(sized(560.0, 40.0)));
    let (r1, r2, r3) = (r.clone(), r.clone(), r.clone());
    let reorder: Rc<Cell<Option<WidgetId>>> = Rc::default();
    let me = reorder.clone();
    let mut bar = TabBar::new()
        .on_select(move |_, i| log(&r1, format!("Tab {i} selected")))
        .on_close(move |_, i| log(&r2, format!("Tab {i} closed")))
        .on_reorder(move |_, from, to| {
            if let Some(id) = me.get() {
                r3.borrow_mut().push(Request::Reorder(id, from, to));
            }
        });
    if small {
        bar = bar.small();
    }
    if always_close {
        bar = bar.always_show_close();
    }
    bar.set_tabs(items, Some(0));
    let id = tree.add_child(holder, bar);
    reorder.set(Some(id));
    id
}

fn play_tabs(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let count = if k.pick("Tabs") == 0 { 3 } else { 6 };
    tab_bar(
        tree,
        at,
        &cx.requests,
        k.pick("Size") == 1,
        k.on("Always show close"),
        tab_items(count, k.on("States")),
    );
}

fn code_tabs(k: &Knobs) -> String {
    let mut s = String::from("let mut bar = TabBar::new()");
    if k.pick("Size") == 1 {
        s += "\n    .small()";
    }
    if k.on("Always show close") {
        // Every tab's ✕, not only the selected and hovered one's (D-437).
        s += "\n    .always_show_close()";
    }
    s += "\n    .on_select(|cx, i| { /* show tab i */ })\n    .on_close(|cx, i| { /* close it */ })\n    .on_reorder(|cx, from, to| { /* move it */ });\nbar.set_tabs(\n    vec![\n        TabItem { title: \"package.json\".into(), ..Default::default() },";
    if k.on("States") {
        s += "\n        TabItem { title: \"settings.toml\".into(), modified: true, ..Default::default() },\n        TabItem { title: \"config.yaml\".into(), working: true, ..Default::default() },\n        // Waits for you (D-474): a still dot where the spinner goes.\n        TabItem { title: \"README.md\".into(), needs_input: true, ..Default::default() },";
    }
    s + "\n    ],\n    Some(0),\n);"
}

fn tabs(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(
        tree,
        doc,
        "Editor tabs (drag one to reorder; hover one to reveal its close button)",
    );
    tab_bar(tree, b, &cx.requests, false, false, tab_items(6, true));
    let b = section(tree, doc, "Small (a tool window's)");
    tab_bar(tree, b, &cx.requests, true, false, tab_items(6, true));
    let b = section(tree, doc, "Every close button shown (always_show_close)");
    tab_bar(tree, b, &cx.requests, false, true, tab_items(6, true));
    // Views of one thing, each with a count (a pull request's page):
    // no closing, no dragging (neither `on_close` nor `on_reorder`).
    let b = section(tree, doc, "Counts (badge), not closable or draggable");
    let holder = tree.add_child(b, Panel::new(sized(560.0, 40.0)));
    let r1 = cx.requests.clone();
    let mut bar = TabBar::new().on_select(move |_, i| log(&r1, format!("Tab {i} selected")));
    bar.set_tabs(
        [
            ("Conversation", 4),
            ("Commits", 2),
            ("Checks", 4),
            ("Files changed", 12),
        ]
        .into_iter()
        .map(|(t, n)| TabItem {
            title: t.into(),
            badge: Some(n.to_string()),
            ..Default::default()
        })
        .collect(),
        Some(0),
    );
    tree.add_child(holder, bar);
}

// ── List ───────────────────────────────────────────────────────────────

fn list_rows(k: &Knobs) -> usize {
    [12, 1_000, 100_000][k.pick("Rows")]
}

fn play_list(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(
        at,
        Panel::new(sized(360.0, 240.0))
            .background(theme::BG)
            .border(1.0, theme::BORDER),
    );
    let r = cx.requests.clone();
    let title = k.text("Row title").to_string();
    tree.add_child(
        holder,
        ListView::new(list_rows(k), move |i| format!("{title} {}", i + 1))
            .on_select(move |_, i| log(&r, format!("List: row {i}"))),
    );
}

fn code_list(k: &Knobs) -> String {
    format!(
        "ListView::new({}, |i| format!(\"{} {{}}\", i + 1))\n    .on_select(|cx, i| {{ /* row i */ }})\n    .on_activate(|cx, i| {{ /* open it */ }})",
        list_rows(k),
        k.text("Row title").replace('"', "\\\"")
    )
}

fn lists(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "10,000 rows");
    let holder = tree.add_child(
        b,
        Panel::new(sized(360.0, 260.0)).border(1.0, theme::BORDER),
    );
    let r1 = cx.requests.clone();
    tree.add_child(
        holder,
        ListView::new(10_000, |i| format!("Row {i}"))
            .on_select(move |_, i| log(&r1, format!("List: row {i}"))),
    );
    let b = section(tree, doc, "Two lines, cut where they're too long");
    let holder = tree.add_child(
        b,
        Panel::new(sized(260.0, 180.0)).border(1.0, theme::BORDER),
    );
    let r2 = cx.requests.clone();
    tree.add_child(
        holder,
        ListView::new(40, |i| {
            format!("Error {i}: what went wrong, in more words than fit")
        })
        .details(|i| format!("file.rs:{} · {} times", 10 * i + 7, i + 1))
        .on_select(move |_, i| log(&r2, format!("List: row {i}"))),
    );
}

// ── Cards ──────────────────────────────────────────────────────────────

fn card_of(k: &Knobs) -> CardRow {
    let tag = Some(k.text("Tag")).filter(|t| !t.is_empty());
    CardRow {
        lead: match k.pick("Lead") {
            0 => dot(false, false, false),
            1 => Lead::Icon(icons::text().clone()),
            2 => Lead::Tile('S', theme::GRAPH_4.into()),
            _ => Lead::None,
        },
        title: k.text("Title").to_string(),
        tags: tag
            .map(|t| Tag::new(t, theme::GRAPH_1))
            .into_iter()
            .collect(),
        detail: k.text("Second line").to_string(),
        note: k.text("Note").to_string(),
        check: None,
    }
}

fn dot(ring: bool, above: bool, below: bool) -> Lead {
    Lead::Dot {
        color: theme::GRAPH_1.into(),
        ring,
        above,
        below,
    }
}

fn play_card(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(sized(420.0, 46.0)));
    tree.add_child(holder, Card::new(card_of(k)));
}

fn code_card(k: &Knobs) -> String {
    let lead = [
        "Lead::Dot { color: theme::GRAPH_1.into(), ring: false, above: false, below: false }",
        "Lead::Icon(icons::text().clone())",
        "Lead::Tile('S', theme::GRAPH_4.into())",
        "Lead::None",
    ][k.pick("Lead")];
    format!(
        "Card::new(CardRow {{\n    lead: {lead},\n    title: {}.into(),\n    tags: vec![Tag::new({}, theme::GRAPH_1)],\n    detail: {}.into(),\n    note: {}.into(),\n    ..Default::default()\n}})",
        lit(k.text("Title")),
        lit(k.text("Tag")),
        lit(k.text("Second line")),
        lit(k.text("Note")),
    )
}

fn cards(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "Listed: a rounded selection in a rounded frame");
    let mut inside = sized(420.0, 194.0);
    let room = LengthPercentage::length(4.0);
    inside.padding = TaffyRect {
        left: room,
        right: room,
        top: room,
        bottom: room,
    };
    let frame = Panel::new(inside).background(theme::PANEL).rounded(9.0);
    let holder = tree.add_child(b, frame.border(1.0, theme::BORDER_STRONG));
    let r = cx.requests.clone();
    let row = |i: usize| CardRow {
        lead: dot(i == 0, i > 0, i < 11),
        title: format!("Change {}", 12 - i),
        tags: match i {
            0 => vec![Tag::new("Current", theme::POSITIVE)],
            2 => vec![Tag::new("main", theme::GRAPH_1)],
            _ => Vec::new(),
        },
        detail: format!("Ada \u{b7} {} hours ago", i + 1),
        note: format!("{:08x}", 0x9e37_79b9_u32.wrapping_mul(i as u32 + 1)),
        check: None,
    };
    let mut list = ListView::cards(12, row)
        .labeled("Changes")
        .on_select(move |_, i| log(&r, format!("Cards: row {i}")));
    list.selected = Some(1);
    tree.add_child(holder, list);
    let b = section(tree, doc, "With nothing in it");
    let frame = Panel::new(sized(420.0, 80.0)).background(theme::PANEL);
    let holder = tree.add_child(b, frame.rounded(9.0).border(1.0, theme::BORDER_STRONG));
    tree.add_child(
        holder,
        ListView::cards(0, |_| CardRow::default()).empty_text("No remotes yet"),
    );
    let b = section(tree, doc, "A badge and pills, on their own");
    for (icon, color) in [
        (icons::vcs_push(), theme::POSITIVE),
        (icons::problem_warning(), theme::WARNING),
        (icons::vcs_branch(), theme::ACCENT),
    ] {
        tree.add_child(b, IconBadge::new(icon, color));
    }
    tree.add_child(b, Pill(Tag::new("New", theme::POSITIVE)));
    tree.add_child(b, Pill(Tag::new("main", theme::GRAPH_1)));
}

// ── List editor ────────────────────────────────────────────────────────

fn list_editor_rows(k: &Knobs) -> Vec<String> {
    let folders = k.pick("Items") == 0;
    let all: &[&str] = if folders {
        &[
            "~/Development",
            "~/work/clients",
            "/opt/projects",
            "~/src/github.com",
            "~/Desktop/scratch",
            "/Volumes/External/archive",
            "~/Documents/notes",
            "~/tmp",
        ]
    } else {
        &[
            "--verbose",
            "--color=always",
            "--jobs=8",
            "--offline",
            "--locked",
            "--frozen",
            "--all-features",
            "--release",
        ]
    };
    let n = [0, 3, 8][k.pick("Rows")];
    all[..n].iter().map(|s| s.to_string()).collect()
}

fn play_list_editor(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(wide(440.0)));
    let r = cx.requests.clone();
    let kind = if k.pick("Items") == 0 {
        ListItems::Folders
    } else {
        ListItems::Text
    };
    let mut l = ListEditor::new(list_editor_rows(k), kind)
        .labeled("Trusted locations")
        .empty_text(if kind == ListItems::Folders {
            "No trusted locations"
        } else {
            "No arguments"
        })
        .on_change(move |v| log(&r, format!("List editor: {}", v.join(", "))));
    if k.on("Reorderable") {
        l = l.reorderable();
    }
    if k.pick("Rows") > 0 {
        l.select_rows(&[1]);
    }
    tree.add_child(holder, l);
}

fn code_list_editor(k: &Knobs) -> String {
    let kind = if k.pick("Items") == 0 {
        "Folders"
    } else {
        "Text"
    };
    let reorder = if k.on("Reorderable") {
        "\n    .reorderable()"
    } else {
        ""
    };
    format!(
        "// In a declarative view, bound to a State<Vec<String>>:\nlist_editor(items, ListItems::{kind})\n    .label(\"Trusted locations\")\n    .empty_text(\"No trusted locations\")\n\n// Imperatively:\nListEditor::new(items, ListItems::{kind}){reorder}\n    .on_change(|items| {{ /* save them */ }})"
    )
}

fn list_editors(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "Empty, and focused with rows selected");
    for (rows, empty) in [
        (Vec::new(), "No trusted locations"),
        (
            vec![
                "~/Development".to_string(),
                "~/work".to_string(),
                "/opt/projects".to_string(),
            ],
            "",
        ),
    ] {
        let holder = tree.add_child(b, Panel::new(wide(320.0)));
        let r = cx.requests.clone();
        let has_rows = !rows.is_empty();
        let mut l = ListEditor::new(rows, ListItems::Folders)
            .empty_text(empty)
            .min_rows(3)
            .on_change(move |v| log(&r, format!("List editor: {}", v.join(", "))));
        if has_rows {
            l.select_rows(&[0, 2]);
        }
        tree.add_child(holder, l);
    }
}

// ── Table ──────────────────────────────────────────────────────────────

/// Rows of made-up people (D-386).
fn people(n: usize) -> MemoryTable {
    const FIRST: [&str; 10] = [
        "Ada", "Grace", "Alan", "Linus", "Barbara", "Edsger", "Margaret", "Dennis", "Frances",
        "Ken",
    ];
    const CITY: [&str; 8] = [
        "London", "New York", "Helsinki", "Zürich", "Tokyo", "Lagos", "Lima", "Oslo",
    ];
    let rows = (0..n)
        .map(|i: usize| {
            vec![
                (i + 1).to_string(),
                format!("{} {}", FIRST[i % 10], (b'A' + (i / 10 % 26) as u8) as char),
                (18 + (i * 7) % 60).to_string(),
                CITY[(i * 3) % 8].to_string(),
                format!("{}@example.com", FIRST[i % 10].to_lowercase()),
            ]
        })
        .collect();
    MemoryTable::new(
        ["id", "name", "age", "city", "email"]
            .map(String::from)
            .to_vec(),
        rows,
    )
}

fn play_table(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let n = if k.pick("Rows") == 0 { 50 } else { 10_000 };
    let mut st = column(8.0);
    st.size = Size {
        width: Dimension::length(560.0),
        height: Dimension::length(360.0),
    };
    let holder = tree.add_child(at, Panel::new(st));
    let table = TableView::new(people(n).shared()).labeled("People");
    let (r1, r2) = (cx.requests.clone(), cx.requests.clone());
    let filter_box = k
        .on("Filter")
        .then(|| tree.add_child(holder, Panel::new(sized(260.0, 28.0))));
    let frame = tree.add_child(
        holder,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .border(1.0, theme::BORDER)
        .clipping(),
    );
    let id = tree.add_child(frame, table);
    if let Some(t) = tree.get_mut_quiet::<TableView>(id) {
        t.set_on_menu(move |_, at, spot| {
            r2.borrow_mut().push(Request::TableMenu(id, at, spot));
        });
    }
    if let Some(filter_box) = filter_box {
        tree.add_child(
            filter_box,
            SearchField::new("Filter rows").on_change(move |_, text| {
                r1.borrow_mut()
                    .push(Request::TableFilter(id, text.to_string()));
            }),
        );
    }
}

fn code_table(k: &Knobs) -> String {
    let n = if k.pick("Rows") == 0 { 50 } else { 10_000 };
    let mut s = format!(
        "let model = MemoryTable::new(columns, rows /* {n} of them */);\nlet table = tree.add_child(frame, TableView::new(model.shared()).labeled(\"People\"));"
    );
    if k.on("Filter") {
        s += "\n// A filter above it:\nSearchField::new(\"Filter rows\")\n    .on_change(move |_, text| { /* table.set_filter(text) */ });";
    }
    s
}

// ── Outline table ──────────────────────────────────────────────────────

fn play_outline(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let row = |depth: usize, name: &str, kind: &str, value: &str| {
        (depth, [name.to_string(), kind.into(), value.into()])
    };
    let model = MemoryOutline {
        headers: ["Key", "Type", "Value"].map(String::from),
        kinds: ["Group", "Text", "Number"].map(String::from).to_vec(),
        group: "Group".into(),
        rows: vec![
            row(0, "Settings", "Group", ""),
            row(1, "Name", "Text", "Fixture"),
            row(1, "Window", "Group", ""),
            row(2, "Width", "Number", "1280"),
            row(2, "Height", "Number", "720"),
            row(1, "Colors", "Group", ""),
            row(2, "Accent", "Text", "#3771e1"),
            row(2, "Warning", "Text", "#f2c55c"),
        ],
        check: |kind, value| match kind {
            "Number" if value.parse::<f64>().is_err() => Err("That isn't a number".into()),
            _ => Ok(()),
        },
        version: 1,
    };
    let mut st = column(8.0);
    st.size = Size {
        width: Dimension::length(560.0),
        height: Dimension::length(320.0),
    };
    let holder = tree.add_child(at, Panel::new(st));
    let filter = k
        .on("Filter")
        .then(|| tree.add_child(holder, Panel::new(sized(260.0, 28.0))));
    let frame = tree.add_child(
        holder,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        })
        .background(theme::BG)
        .border(1.0, theme::BORDER)
        .clipping(),
    );
    let mut table = OutlineTable::new(model.shared()).labeled("Settings");
    if k.on("Expanded") {
        table.set_all_open(true);
    }
    let id = tree.add_child(frame, table);
    if let Some(filter) = filter {
        let r = cx.requests.clone();
        tree.add_child(
            filter,
            SearchField::new("Filter rows").on_change(move |_, text| {
                r.borrow_mut()
                    .push(Request::OutlineFilter(id, text.to_string()));
            }),
        );
    }
}

fn code_outline(k: &Knobs) -> String {
    let mut s = String::from(
        "// `model` implements OutlineModel: its rows, and the changes asked of it.\nlet mut table = OutlineTable::new(model).labeled(\"Settings\");",
    );
    if k.on("Expanded") {
        s += "\ntable.set_all_open(true);";
    }
    s += "\nlet table = tree.add_child(frame, table);";
    if k.on("Filter") {
        s += "\n// A filter above it:\nSearchField::new(\"Filter rows\")\n    .on_change(move |_, text| { /* table.set_filter(text) */ });";
    }
    s
}

// ── Tree ───────────────────────────────────────────────────────────────

fn file_tree() -> FileTree {
    let mut nodes = vec![Node {
        name: "project".into(),
        parent: 0,
        children: vec![1, 5],
        is_dir: true,
        depth: 0,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }];
    let mut add = |name: &str, parent: u32, is_dir: bool, depth: u16, children: Vec<u32>| {
        nodes.push(Node {
            name: name.into(),
            parent,
            children,
            is_dir,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        })
    };
    add("src", 0, true, 1, vec![2, 3, 4]); // 1
    add("data.json", 1, false, 2, vec![]); // 2
    add("notes.txt", 1, false, 2, vec![]); // 3
    add(
        "a_document_with_a_very_long_name_indeed.md",
        1,
        false,
        2,
        vec![],
    ); // 4
    add("settings.toml", 0, false, 1, vec![]); // 5
    FileTree {
        root: PathBuf::from("/project"),
        nodes,
        mounts: Vec::new(),
    }
}

fn play_tree(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(
        at,
        Panel::new(sized(320.0, 200.0))
            .background(theme::BG)
            .border(1.0, theme::BORDER),
    );
    let r = cx.requests.clone();
    let mut view = TreeView::new(file_tree())
        .on_open(move |_, p| log(&r, format!("Tree: open {}", p.display())));
    if k.on("Checkboxes") {
        view = view.checkable();
    }
    if k.on("Icons") {
        view = view.icons(|name, dir| {
            Some(if dir {
                icons::folder().clone()
            } else {
                icons::for_file(name).clone()
            })
        });
    }
    if k.on("Details") {
        let mut details = vec![None; 6];
        details[2] = Some(vec!["+12".into(), "\u{2212}3".into()]);
        details[4] = Some(vec!["+240".into(), String::new()]);
        view.set_node_details(details);
    }
    if k.on("States") {
        let mut states = vec![None; 6];
        states[2] = Some(NodeState {
            spinning: true,
            dot: None,
            text: "Working".into(),
        });
        states[3] = Some(NodeState {
            spinning: false,
            dot: Some(theme::ATTENTION.into()),
            text: "Needs input".into(),
        });
        view.set_node_states(states);
    }
    if k.on("Expanded") {
        view.expand_all();
    }
    tree.add_child(holder, view);
}

fn code_tree(k: &Knobs) -> String {
    let mut s = String::from("let mut view = TreeView::new(FileTree::scan(&root)?)");
    if k.on("Icons") {
        s += "\n    .icons(|name, dir| Some(if dir { icons::folder() } else { icons::for_file(name) }.clone()))";
    }
    if k.on("Checkboxes") {
        // A box before each icon (D-436): `checked_paths()`.
        s += "\n    .checkable()";
    }
    s += "\n    .on_open(|cx, path| { /* open the file */ });";
    if k.on("Details") {
        s += "\n// Right-aligned columns per node: lines added, removed.\nview.set_node_details(details);";
    }
    if k.on("States") {
        s += "\n// A row's state on its icon: a spinner, or a dot, and its words.\nview.set_node_states(vec![None, None, Some(NodeState { spinning: true, dot: None, text: \"Working\".into() }), /* … */]);";
    }
    if k.on("Expanded") {
        s += "\nview.expand_all();";
    }
    s
}

fn trees(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    // Every kind of folder (D-382), from a scratch folder: the excluded
    // one is read when it's expanded.
    let b = section(
        tree,
        doc,
        "Folders by kind: sources, tests, resources, generated, excluded (read when expanded)",
    );
    let holder = tree.add_child(
        b,
        Panel::new(sized(320.0, 236.0)).border(1.0, theme::BORDER),
    );
    let root = std::env::temp_dir().join("oxide-kitchen-sink-folders");
    for (dir, file) in [
        ("src", "main.rs"),
        ("tests", "smoke.rs"),
        ("resources", "logo.svg"),
        ("test-resources", "fixture.json"),
        ("generated", "bindings.rs"),
        ("target/debug", "app"),
        ("docs", "guide.md"),
    ] {
        let _ = std::fs::create_dir_all(root.join(dir));
        let _ = std::fs::write(root.join(dir).join(file), "");
    }
    let mut rules = ScanRules::default();
    for (path, kind) in [
        ("src", FolderKind::Sources),
        ("tests", FolderKind::TestSources),
        ("resources", FolderKind::Resources),
        ("test-resources", FolderKind::TestResources),
        ("generated", FolderKind::GeneratedSources),
        ("target", FolderKind::Excluded),
    ] {
        rules.marks.insert(path.into(), Some(kind));
    }
    if let Ok(files) = FileTree::scan_rules(&root, &rules) {
        let r2 = cx.requests.clone();
        let mut view = TreeView::new(files)
            .on_open(move |_, p| log(&r2, format!("Tree: open {}", p.display())));
        view.set_scan_rules(rules);
        tree.add_child(holder, view);
    }
}

// ── Panel ──────────────────────────────────────────────────────────────

const PANEL_FILLS: [theme::Token; 4] = [theme::CARD, theme::FILL, theme::POPUP, theme::SHELL];

fn play_panel(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let mut s = sized(220.0, 120.0);
    s.padding = pad(14.0, 14.0, 14.0, 14.0);
    let mut p = Panel::new(s).rounded(k.choice("Radius").parse().unwrap_or(0.0));
    if k.on("Fill") {
        p = p.background(PANEL_FILLS[k.pick("Fill color")]);
    }
    if k.on("Border") {
        p = p.border(1.0, theme::BORDER_STRONG);
    }
    let p = tree.add_child(at, p);
    tree.add_child(
        p,
        Label::new("Content")
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
}

fn code_panel(k: &Knobs) -> String {
    let mut s = String::from(
        "let mut style = sized(220.0, 120.0);\nstyle.padding = /* 14 px all round */;\nPanel::new(style)",
    );
    if k.on("Fill") {
        s += &format!("\n    .background(theme::{})", k.choice("Fill color"));
    }
    if k.on("Border") {
        s += "\n    .border(1.0, theme::BORDER_STRONG)";
    }
    let r = k.choice("Radius");
    if r != "0" {
        s += &format!("\n    .rounded({r}.0)");
    }
    s
}

fn panels(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let b = section(tree, doc, "Fill, border, rounded, island");
    let card = |tree: &mut WidgetTree, panel: Panel, text: &str| {
        let p = tree.add_child(b, panel);
        tree.add_child(p, Label::new(text));
    };
    let base = || {
        let mut s = sized(140.0, 80.0);
        s.padding = pad(10.0, 10.0, 10.0, 10.0);
        Panel::new(s)
    };
    card(tree, base().background(theme::SHELL), "Fill");
    card(tree, base().border(1.0, theme::BORDER), "Border");
    card(
        tree,
        base().background(theme::SHELL).rounded(8.0),
        "Rounded",
    );
    card(
        tree,
        base().island(10.0, theme::CARD).background(theme::BG),
        "Island",
    );
}

// ── Scroll view ────────────────────────────────────────────────────────

fn play_scroll(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let n: usize = k.choice("Lines").parse().unwrap_or(50);
    let holder = tree.add_child(
        at,
        Panel::new(sized(360.0, 200.0))
            .background(theme::BG)
            .border(1.0, theme::BORDER)
            .clipping(),
    );
    let mut st = column(4.0);
    st.padding = pad(8.0, 12.0, 8.0, 12.0);
    let (_, inner) = scroll_view(tree, holder, st);
    for i in 0..n {
        tree.add_child(inner, Label::new(format!("Line {} of the document", i + 1)));
    }
}

fn code_scroll(k: &Knobs) -> String {
    format!(
        "let (scroll, document) = scroll_view(tree, holder, column(4.0));\nfor i in 0..{} {{\n    tree.add_child(document, Label::new(format!(\"Line {{i}}\")));\n}}",
        k.choice("Lines")
    )
}

// ── Split view ─────────────────────────────────────────────────────────

fn play_split_view(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let lead: f32 = k.choice("Leading width").parse().unwrap_or(220.0);
    let least: f32 = k.choice("Least width").parse().unwrap_or(60.0);
    let holder = tree.add_child(
        at,
        Panel::new(sized(540.0, 200.0))
            .background(theme::BG)
            .border(1.0, theme::BORDER)
            .clipping(),
    );
    let mut st = column(0.0);
    st.padding = pad(10.0, 12.0, 10.0, 12.0);
    let left = tree.add(Panel::new(st.clone()).background(theme::SHELL));
    tree.add_child(left, Label::new("Leading (sized)").size(12.0));
    let right = tree.add(Panel::new(st));
    tree.add_child(right, Label::new("Trailing (flexible)").size(12.0));
    split_view(tree, holder, left, right, lead, least);
}

fn code_split_view(k: &Knobs) -> String {
    format!(
        "let leading = tree.add(Panel::new(column(0.0)));\nlet trailing = tree.add(Panel::new(column(0.0)));\n// The leading pane {} px wide, neither under {} px.\nsplit_view(tree, holder, leading, trailing, {}.0, {}.0);",
        k.choice("Leading width"),
        k.choice("Least width"),
        k.choice("Leading width"),
        k.choice("Least width")
    )
}

// ── Weighted row ───────────────────────────────────────────────────────

/// A toolbar's items and their weights (`None`: always there).
const WEIGHTED: [(&str, Option<u32>); 6] = [
    ("Run", Some(6)),
    ("Debug", Some(5)),
    ("Build", Some(4)),
    ("Test", Some(3)),
    ("Coverage", Some(2)),
    ("Profile", Some(1)),
];

fn play_weighted(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let room: f32 = k.choice("Room").parse().unwrap_or(560.0);
    let gap: f32 = k.choice("Gap").parse().unwrap_or(8.0);
    let mut st = sized(room, 48.0);
    st.padding = pad(0.0, 10.0, 0.0, 10.0);
    let holder = tree.add_child(
        at,
        Panel::new(st)
            .background(theme::BG)
            .border(1.0, theme::BORDER)
            .rounded(6.0)
            .clipping(),
    );
    let row = tree.add_child(holder, Panel::weighted_row(gap));
    tree.add_child(row, Label::new("axum-service").size(13.0));
    for (title, weight) in WEIGHTED {
        let b = tree.add_child(
            row,
            Button::new(format!("{title} · {}", weight.unwrap_or(0)))
                .outlined()
                .size(ButtonSize::Compact),
        );
        tree.set_drop_weight(b, weight);
    }
}

fn code_weighted(k: &Knobs) -> String {
    format!(
        "let row = tree.add_child(holder, Panel::weighted_row({}.0));\n// No weight: always there.\ntree.add_child(row, Label::new(\"axum-service\"));\nfor (title, weight) in [(\"Run\", 6), (\"Debug\", 5), /* … */ (\"Profile\", 1)] {{\n    let b = tree.add_child(row, Button::new(title));\n    // The lowest go first when they don't fit.\n    tree.set_drop_weight(b, Some(weight));\n}}\n// In a holder {} px wide.",
        k.choice("Gap"),
        k.choice("Room")
    )
}

// ── Label ──────────────────────────────────────────────────────────────

const LABEL_COLOURS: [(theme::Token, &str); 5] = [
    (theme::UI_TEXT, "UI_TEXT"),
    (theme::UI_TEXT_SECONDARY, "UI_TEXT_SECONDARY"),
    (theme::UI_TEXT_MUTED, "UI_TEXT_MUTED"),
    (theme::LINK, "LINK"),
    (theme::ERROR_TEXT, "ERROR_TEXT"),
];

fn play_label(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let size: f32 = k.choice("Size").parse().unwrap_or(13.0);
    let mut l = Label::new(k.text("Text"))
        .size(size)
        .color(LABEL_COLOURS[k.pick("Color")].0);
    if k.on("Bold") {
        l = l.bold();
    }
    if k.on("Elide to 160 px") {
        let holder = tree.add_child(
            at,
            Panel::new(sized(160.0, size * 1.6)).border(1.0, theme::FOCUS_RING),
        );
        tree.add_child(holder, l.elide());
    } else if k.on("Wrap at 160 px") {
        tree.add_child(at, l.wrap(160.0));
    } else {
        tree.add_child(at, l);
    }
}

fn code_label(k: &Knobs) -> String {
    let mut s = format!("Label::new({})", lit(k.text("Text")));
    if k.choice("Size") != "13" {
        s += &format!("\n    .size({}.0)", k.choice("Size"));
    }
    if k.on("Bold") {
        s += "\n    .bold()";
    }
    if k.pick("Color") != 0 {
        s += &format!("\n    .color(theme::{})", LABEL_COLOURS[k.pick("Color")].1);
    }
    if k.on("Elide to 160 px") {
        s += "\n    .elide()";
    } else if k.on("Wrap at 160 px") {
        s += "\n    .wrap(160.0)";
    }
    s
}

fn labels(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let b = section(tree, doc, "Sizes and weights");
    for (text, size) in [("Small 11", 11.0), ("Body 13", 13.0), ("Title 16", 16.0)] {
        tree.add_child(b, Label::new(text).size(size));
    }
    tree.add_child(b, Label::new("Bold").bold());
    let b = section(tree, doc, "Colors (theme tokens)");
    for (token, name) in LABEL_COLOURS {
        tree.add_child(b, Label::new(name).color(token));
    }
    let b = section(tree, doc, "Elided to a 160 px box");
    let holder = tree.add_child(b, Panel::new(sized(160.0, 20.0)));
    tree.add_child(
        holder,
        Label::new("A label far too long to fit in the room it was given").elide(),
    );
    let b = section(tree, doc, "Wrapped at 160 px");
    tree.add_child(
        b,
        Label::new("A sentence too long for one line, naming src/a/folder/with/a_long_name.rs")
            .wrap(160.0),
    );
}

// ── Markdown ───────────────────────────────────────────────────────────

const MD_PROSE: &str = r#"# A heading

Some prose with `inline code`, **bold**, *italic* and a [link](https://example.com). A second sentence, so the paragraph wraps in a narrow column and shows its line height.

## A list

- A list item
- Another, with more words so that it wraps onto a second line, which starts under the item's text rather than under its bullet
- A third, with a list inside:
  - Nested, and long enough that its second line hangs under its own text too
  - Another nested item

1. Numbered, with a long first item whose later lines line up with its text, not with its number
2. A second step

### A table

| Column | Kind | Notes |
|---|---|---|
| `id` | number | the key |
| `name` | text | shown |
"#;

const MD_CODE: &str = r#"## Code, colored by its language

```rust
/// A point in the plane.
#[derive(Debug, Clone, Copy)]
pub struct Point {
    x: f32,
    y: f32,
}

impl Point {
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}
```

```ts
export async function load(url: string): Promise<string[]> {
  const res = await fetch(url);
  return (await res.json()) as string[];
}
```

```json
{ "name": "oxide", "version": "0.1.0", "private": true }
```

A long code block folds; hover it for the copy button:

```rust
fn long() {
    let a = 1;
    let b = 2;
    let c = 3;
    let d = 4;
    let e = 5;
    let f = 6;
    let g = 7;
    let h = 8;
    let i = 9;
    let j = 10;
    let k = 11;
    let l = 12;
    let m = 13;
    let n = 14;
}
```
"#;

const MD_DIAGRAM: &str = r#"## Diagrams

```mermaid
flowchart LR
  A[Open a file] --> B{Has a grammar?}
  B -- yes --> C[Colour it]
  B -- no --> D[Plain text]
```

```mermaid
sequenceDiagram
  participant Editor
  participant Server
  Editor->>Server: didChange
  Server-->>Editor: diagnostics
  Note over Editor,Server: incremental
```

A diagram with a mistake shows why:

```mermaid
flowchart LR
  A --> [[[
```
"#;

fn play_markdown(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let (styler, diagrams) = &*cx.looks;
    let text = match k.pick("Content") {
        0 => MD_PROSE.to_string(),
        1 => MD_CODE.to_string(),
        2 => MD_DIAGRAM.to_string(),
        _ => format!("{MD_PROSE}\n{MD_CODE}\n{MD_DIAGRAM}"),
    };
    let document = k.pick("Mode") == 0;
    let mut st = wide(if document { 560.0 } else { 480.0 });
    st.padding = pad(20.0, 24.0, 20.0, 24.0);
    let holder = tree.add_child(
        at,
        Panel::new(st)
            .background(theme::BG)
            .border(1.0, theme::BORDER)
            .rounded(8.0),
    );
    let mut page = DocPopup::embedded("", None);
    if document {
        page = page.document();
    }
    if k.on("Dense") {
        page = page.dense();
    }
    page.set_diagrams(Some(diagrams.clone()));
    page.set_markdown(&text, Some(styler));
    tree.add_child(holder, page);
}

fn code_markdown(k: &Knobs) -> String {
    let mut s = String::from("let mut page = DocPopup::embedded(\"\", None)");
    if k.pick("Mode") == 0 {
        s += "\n    .document()";
    }
    if k.on("Dense") {
        s += "\n    .dense()";
    }
    s + ";\n// Code colors and diagrams come from the languages (D-385).\npage.set_diagrams(Some(diagrams));\npage.set_markdown(markdown, Some(&styler));"
}

// ── Progress ───────────────────────────────────────────────────────────

fn play_progress(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let kind = k.pick("Kind");
    let mut line = row(10.0);
    line.flex_wrap = oxide_ui::kit::taffy::FlexWrap::NoWrap;
    let l = tree.add_child(at, Panel::new(line));
    if kind != 1 {
        tree.add_child(l, Spinner::new());
    }
    if kind != 0 {
        let mut s = Shimmer::new(k.text("Text"));
        s.set_active(true);
        tree.add_child(l, s);
    }
}

fn code_progress(k: &Knobs) -> String {
    let mut s = String::new();
    if k.pick("Kind") != 1 {
        s += "tree.add_child(row, Spinner::new());\n";
    }
    if k.pick("Kind") != 0 {
        s += &format!(
            "let mut text = Shimmer::new({});\ntext.set_active(true); // false when the work ends\ntree.add_child(row, text);",
            lit(k.text("Text"))
        );
    }
    s
}

fn progress(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let b = section(tree, doc, "Spinner");
    tree.add_child(b, Spinner::new());
    let b = section(tree, doc, "Shimmering text (live work)");
    let mut s = Shimmer::new("Running a command…");
    s.set_active(true);
    tree.add_child(b, s);
    let b = section(tree, doc, "Hairline");
    let holder = tree.add_child(b, Panel::new(sized(300.0, 1.0)));
    tree.add_child(holder, Hairline(theme::BORDER.into()));
}

// ── Waveform ───────────────────────────────────────────────────────────

fn play_waveform(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, _: &Ctx) {
    let every = std::time::Duration::from_millis(50);
    // Ten minutes of it, 20 seconds in: syllables, words and pauses.
    let levels = (0..12_000)
        .map(|i| {
            let t = i as f32;
            let word = ((t * 0.13).sin() + (t * 0.031).sin() * 0.8).max(0.0);
            let quiet = 0.0015;
            if k.pick("Sound") == 1 {
                quiet
            } else {
                quiet + 0.12 * word * (0.55 + 0.45 * (t * 1.7).sin())
            }
        })
        .collect();
    let now = std::time::Instant::now();
    let since = now
        .checked_sub(std::time::Duration::from_secs(20))
        .unwrap_or(now);
    let levels = std::sync::Arc::new(std::sync::Mutex::new(levels));
    let mut w = Waveform::new(levels, every, since);
    if k.pick("State") == 1 {
        w.finish();
    }
    let width = k.choice("Width").parse().unwrap_or(400.0);
    let holder = tree.add_child(at, Panel::new(sized(width, 24.0)));
    tree.add_child(holder, w);
}

fn code_waveform(k: &Knobs) -> String {
    let mut s = "// `levels`: how loud each moment was, filled by the audio thread.\nlet wave = tree.add_child(row, Waveform::new(levels, every, began));".to_string();
    if k.pick("State") == 1 {
        s += "\ntree.get_mut::<Waveform>(wave).unwrap().finish();";
    }
    s
}

// ── Progress bar ───────────────────────────────────────────────────────

fn bar_value(k: &Knobs) -> f32 {
    k.choice("Value")
        .trim_end_matches('%')
        .parse::<f32>()
        .unwrap_or(40.0)
        / 100.0
}

fn play_progress_bar(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let width: f32 = k.choice("Width").parse().unwrap_or(400.0);
    let determinate = k.pick("Mode") == 0;
    let mut bar = if determinate {
        ProgressBar::determinate(bar_value(k))
    } else {
        ProgressBar::indeterminate()
    }
    .width(width);
    if k.pick("Style") == 1 {
        bar = bar.wavy();
    }
    let mut st = column(10.0);
    st.size.width = Dimension::length(width);
    let holder = tree.add_child(at, Panel::new(st));
    let mut head = row(0.0);
    head.flex_wrap = oxide_ui::kit::taffy::FlexWrap::NoWrap;
    head.justify_content = oxide_ui::kit::taffy::JustifyContent::SPACE_BETWEEN;
    let head = tree.add_child(holder, Panel::new(head));
    tree.add_child(head, Label::new("Indexing project files").size(12.0));
    let percent = determinate.then(|| {
        tree.add_child(
            head,
            Label::new(k.choice("Value"))
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        )
    });
    let id = tree.add_child(holder, bar);
    if determinate {
        // Step it on to see the fill ease to its new value.
        let r = cx.requests.clone();
        tree.add_child(
            at,
            Button::new("+10%").on_click(move |cx| {
                let Some(b) = cx.widget_mut::<ProgressBar>(id) else {
                    return;
                };
                let v = b.value().unwrap_or(0.0);
                let next = if v >= 0.999 { 0.0 } else { (v + 0.1).min(1.0) };
                b.set_value(Some(next));
                let text = format!("{}%", (next * 100.0).round());
                if let Some(p) = percent
                    && let Some(l) = cx.widget_mut::<Label>(p)
                {
                    l.set_text(text.clone());
                }
                log(&r, format!("Progress bar: {text}"));
            }),
        );
    }
}

fn code_progress_bar(k: &Knobs) -> String {
    let mut s = if k.pick("Mode") == 0 {
        format!("ProgressBar::determinate({:.2})", bar_value(k))
    } else {
        "ProgressBar::indeterminate()".to_string()
    };
    if k.pick("Style") == 1 {
        s += "\n    .wavy()";
    }
    s += &format!("\n    .width({}.0)", k.choice("Width"));
    if k.pick("Mode") == 0 {
        s += "\n// Later, through tree.get_mut (the fill eases there):\n// bar.set_value(Some(done as f32 / total as f32));";
    }
    s
}

fn progress_bars(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    for (caption, wavy) in [
        ("Flat: 30%, 80%, indeterminate", false),
        ("Wavy: 30%, 80%, indeterminate", true),
    ] {
        let b = section(tree, doc, caption);
        let col = tree.add_child(b, Panel::new(column(18.0)));
        for bar in [
            ProgressBar::determinate(0.3),
            ProgressBar::determinate(0.8),
            ProgressBar::indeterminate(),
        ] {
            let bar = bar.width(360.0);
            tree.add_child(col, if wavy { bar.wavy() } else { bar });
        }
    }
}

// ── Fade in ────────────────────────────────────────────────────────────

fn play_fade(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let holder = tree.add_child(at, Panel::new(sized(320.0, 40.0)));
    let text = k.text("Text").to_string();
    fade_text(tree, holder, &text);
    let r = cx.requests.clone();
    tree.add_child(
        at,
        Button::new("Replay").on_click(move |_| r.borrow_mut().push(Request::Replay(holder))),
    );
    FADE_TEXT.with(|t| *t.borrow_mut() = text);
}

thread_local! {
    /// What Replay fades in (the playground's text).
    static FADE_TEXT: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
}

fn code_fade(k: &Knobs) -> String {
    format!(
        "// Each time a row arrives:\nlet row = tree.add_child(log, FadeIn::new(column(0.0)));\ntree.add_child(row, Label::new({}));",
        lit(k.text("Text"))
    )
}

pub fn fade_into(tree: &mut WidgetTree, holder: WidgetId) {
    let text = FADE_TEXT.with(|t| t.borrow().clone());
    fade_text(tree, holder, &text);
}

// ── Toasts ─────────────────────────────────────────────────────────────

const TOAST_LEVELS: [ToastLevel; 3] = [ToastLevel::Info, ToastLevel::Warning, ToastLevel::Error];

/// The playground's toast (its id is the window's).
fn toast_of(k: &Knobs) -> Toast {
    let mut t = Toast::new(0, TOAST_LEVELS[k.pick("Level")], k.text("Title")).body(k.text("Text"));
    if k.on("Links") {
        t = t.action("Show Log").action("Undo");
    }
    t
}

fn play_toasts(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    let r = cx.requests.clone();
    let t = toast_of(k);
    tree.add_child(
        at,
        Button::new("Show Toast")
            .default_button()
            .on_click(move |_| r.borrow_mut().push(Request::Toasts(vec![t.clone()]))),
    );
}

fn code_toasts(k: &Knobs) -> String {
    let level = ["Info", "Warning", "Error"][k.pick("Level")];
    let mut make = format!(
        "Toast::new(id, ToastLevel::{level}, {})\n    .body({})",
        lit(k.text("Title")),
        lit(k.text("Text"))
    );
    if k.on("Links") {
        make.push_str("\n    .action(\"Show Log\")\n    .action(\"Undo\")");
    }
    format!(
        "// Once, with the window's state:\nlet mut toaster = Toaster::new();\n\n// When something happens (ids are yours, one per toast):\ntoaster.push({make});\n\n// Each frame, over the area it shows at the bottom right of:\ntoaster.run(tree, area);\nfor (id, link) in toaster.take_clicked() {{\n    // Toast `id`'s link `link` was clicked.\n}}"
    )
}

fn toasts(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(
        tree,
        doc,
        "Several at once: hover the stack to open it out, swipe one right or down to send it",
    );
    let r = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Show Three").on_click(move |_| {
            r.borrow_mut().push(Request::Toasts(vec![
                Toast::new(0, ToastLevel::Info, "Indexing finished").body("1,204 files in 3.2 s."),
                Toast::new(0, ToastLevel::Warning, "rustfmt isn't installed")
                    .body("Reformat Code used the language server's formatting.")
                    .action("Install"),
                Toast::new(0, ToastLevel::Error, "Build failed")
                    .body("error[E0308]: mismatched types\n  --> src/main.rs:4:18")
                    .action("Show Log"),
            ]))
        }),
    );
    let b = section(tree, doc, "Long text: cut at six lines");
    let r = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Show a Long One").on_click(move |_| {
            let body = (1..=12)
                .map(|i| format!("warning: unused variable `x{i}`"))
                .collect::<Vec<_>>()
                .join("\n");
            r.borrow_mut().push(Request::Toasts(vec![
                Toast::new(0, ToastLevel::Warning, "cargo check: 12 warnings").body(body),
            ]))
        }),
    );
}

fn fade_text(tree: &mut WidgetTree, holder: WidgetId, text: &str) {
    for c in tree.children(holder).to_vec() {
        tree.remove(c);
    }
    let mut st = column(0.0);
    st.flex_direction = FlexDirection::Column;
    let f = tree.add_child(holder, FadeIn::new(st));
    tree.add_child(f, Label::new(text));
}

// ── Popups and menus ───────────────────────────────────────────────────

pub fn menu_entries() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Item(
            MenuRow::new("Copy", 0)
                .icon(icons::general_copy())
                .keys("⌘C"),
        ),
        MenuEntry::Item(MenuRow::new("Paste", 1).keys("⌘V")),
        MenuEntry::Item(MenuRow::new("Disabled", 2).enabled(false)),
        MenuEntry::Separator,
        MenuEntry::Item(MenuRow::submenu(
            "More",
            vec![
                MenuEntry::Item(MenuRow::new("First", 3)),
                MenuEntry::Item(MenuRow::new("Second", 4)),
            ],
        )),
        MenuEntry::Separator,
        MenuEntry::Item(MenuRow::new("Delete", 5).danger()),
    ]
}

/// A label picker's rows: each label's colour as a dot, the first ticked.
fn picker_entries() -> Vec<MenuEntry> {
    [("bug", "d73a4a"), ("enhancement", "a2eeef"), ("documentation", "0075ca")]
        .iter()
        .enumerate()
        .map(|(i, (name, hex))| {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="5.5" fill="#{hex}"/></svg>"##
            );
            let mut row = MenuRow::new(*name, i);
            if let Some(dot) = oxide_render::Icon::from_svg(svg.as_bytes()) {
                row = row.mark(dot);
            }
            if i == 0 {
                row = row.icon(icons::actions_checked());
            }
            MenuEntry::Item(row)
        })
        .collect()
}

fn popup_items() -> Vec<PopupItem> {
    ["Button", "ButtonGroup", "ButtonStyle", "Buttons"]
        .iter()
        .map(|l| PopupItem {
            label: l.to_string(),
            detail: "oxide_ui::kit".into(),
            ..Default::default()
        })
        .collect()
}

fn play_popups(tree: &mut WidgetTree, at: WidgetId, k: &Knobs, cx: &Ctx) {
    match k.pick("Show") {
        0 => {
            let menu = tree.add_child(at, Panel::new(sized(260.0, 250.0)));
            let mut m = if k.on("Picker (ticking)") {
                // A picker (D-1150): a heading, a filter, rows with a
                // colour mark, ticked as they're chosen; it stays open.
                ContextMenu::new(picker_entries(), Rc::default())
                    .heading("Apply labels to this pull request")
                    .searchable("Filter labels")
                    .ticking(icons::actions_checked())
            } else {
                ContextMenu::new(menu_entries(), Rc::default())
            };
            if k.on("Menu footer") {
                m = m.footer("Press ⌫ to clear the filter").on_delete(99);
            }
            tree.add_child(menu, m);
        }
        1 => {
            let holder = tree.add_child(at, Panel::new(sized(280.0, 140.0)));
            let r = cx.requests.clone();
            tree.add_child(
                holder,
                PopupList::new(popup_items(), 1)
                    .on_accept(move |_, i| log(&r, format!("Popup list: {i}"))),
            );
        }
        _ => {
            tree.add_child(at, Tooltip::new(k.text("Tooltip")));
        }
    }
}

fn code_popups(k: &Knobs) -> String {
    match k.pick("Show") {
        0 if k.on("Picker (ticking)") => "let chosen: Rc<Cell<Option<usize>>> = Rc::default();\nlet menu = ContextMenu::new(entries, chosen.clone())\n    // A title over the filter and rows (D-1150).\n    .heading(\"Apply labels to this pull request\")\n    .searchable(\"Filter labels\")\n    // Rows tick as they're chosen; the menu stays open.\n    .ticking(icons::actions_checked());\n// Each row: MenuRow::new(name, i).mark(colour_dot)\nContextMenu::show_menu(tree, menu, at);\n// Read each choice from `chosen`; act once it's closed.".into(),
        0 if k.on("Menu footer") => "let chosen: Rc<Cell<Option<usize>>> = Rc::default();\nlet menu = ContextMenu::new(entries, chosen.clone())\n    // A hint under the rows; ⌫ or ⌦ chooses 99 (D-436).\n    .footer(\"Press ⌫ to clear the filter\")\n    .on_delete(99);\nContextMenu::show_menu(tree, menu, at);".into(),
        0 => "let chosen: Rc<Cell<Option<usize>>> = Rc::default();\nContextMenu::show(tree, vec![\n    MenuEntry::Item(MenuRow::new(\"Copy\", 0).icon(icons::general_copy()).keys(\"⌘C\")),\n    MenuEntry::Item(MenuRow::new(\"Paste\", 1).keys(\"⌘V\")),\n    MenuEntry::Separator,\n    MenuEntry::Item(MenuRow::new(\"Delete\", 5).danger()),\n], at, chosen.clone());\n// Read `chosen` on the next frame.".into(),
        1 => "PopupList::new(items, 1)\n    .on_accept(|cx, i| { /* insert item i */ })".into(),
        _ => format!("Tooltip::new({})", lit(k.text("Tooltip"))),
    }
}

fn popups(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let b = section(tree, doc, "The real thing");
    let r1 = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Show Dialog…").on_click(move |_| r1.borrow_mut().push(Request::Dialog)),
    );
    let r3 = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Show Dialog With a Header…")
            .on_click(move |_| r3.borrow_mut().push(Request::HeadedDialog)),
    );
    let r2 = cx.requests.clone();
    tree.add_child(
        b,
        Button::new("Show Context Menu").on_click(move |cx| {
            let f = cx.frame_of(cx.id());
            r2.borrow_mut().push(Request::Menu((f.x, f.y + f.h + 4.0)))
        }),
    );
    let b = section(
        tree,
        doc,
        "As they draw: a popup list, a context menu, a tooltip",
    );
    let holder = tree.add_child(b, Panel::new(sized(260.0, 140.0)));
    let r3 = cx.requests.clone();
    tree.add_child(
        holder,
        PopupList::new(popup_items(), 1)
            .on_accept(move |_, i| log(&r3, format!("Popup list: {i}"))),
    );
    let menu = tree.add_child(b, Panel::new(sized(220.0, 220.0)));
    tree.add_child(menu, ContextMenu::new(menu_entries(), Rc::default()));
    tree.add_child(b, Tooltip::new("A tooltip: what this does"));
}
