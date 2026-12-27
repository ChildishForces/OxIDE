//! The theme's colour tokens (D-339): one constant per key a theme file
//! sets. A token is an index; `Token::get` reads the current theme.
//!
//! Keys are `section.name` (a TOML table and a key in it). Every built-in
//! theme sets every key (a test checks it); user themes extend one.

use super::Token;

macro_rules! tokens {
    ($( $(#[$m:meta])* $name:ident = $key:literal; )*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms, dead_code)]
        enum Index { $($name),* }
        $( $(#[$m])* pub const $name: Token = Token(Index::$name as u16); )*
        /// Every token's key, by index.
        pub const KEYS: &[&str] = &[$($key),*];
    };
}

tokens! {
    // ── Surfaces ──
    /// The islands: editor, tool windows and their lists (D-119).
    BG = "ui.background";
    /// The window's chrome around the islands (D-108); also hairlines.
    SHELL = "ui.shell";
    /// Tool windows and their lists.
    PANEL = "ui.panel";
    /// Popups, tooltips and fields over panels (D-113).
    POPUP = "ui.popup";
    /// Menus and list popups (the branch popup, its commits).
    MENU = "ui.menu";
    /// Dialogs (Settings) and the fields in them.
    DIALOG = "ui.dialog";
    /// Cards in the agent's chat (questions, plans).
    CARD = "ui.card";
    /// An information banner over a view (the Terminal's suggestion to
    /// configure an MCP client, D-693): IntelliJ's editor notification.
    BANNER = "ui.banner";
    /// Code blocks and documents inside popups and cards.
    CODE_BLOCK = "ui.code_block";
    /// A recessed area in a dialog holding sections (D-1062: a pipeline's
    /// steps): darker than the dialog, so `FILL_CONTROL` sections stand
    /// out on it.
    WELL = "ui.well";
    /// A raised fill: chips, tracks, a row's background on hover.
    FILL = "ui.fill";
    /// A stronger fill: progress tracks, a hovered chip.
    FILL_STRONG = "ui.fill_strong";
    /// A faint fill: options, hovered log rows.
    FILL_SUBTLE = "ui.fill_subtle";
    /// The status bar's and breadcrumbs' hovered item.
    FILL_HOVER = "ui.fill_hover";
    /// Dropdowns and the run configuration fields' backgrounds.
    FILL_CONTROL = "ui.fill_control";
    /// Hover over rows in lists and popups.
    HOVER = "ui.hover";
    /// Hover over toolbar buttons, tabs, notifications.
    HOVER_STRONG = "ui.hover_strong";
    /// A pressed toolbar button.
    PRESSED = "ui.pressed";
    /// A hovered row in Find in Files.
    ROW_HOVER = "ui.row_hover";
    /// A finished, successful progress bar (a run's tests).
    PROGRESS_OK = "ui.progress_ok";
    /// A list's hovered row (kit `List`).
    LIST_HOVER = "ui.list_hover";
    /// Icon bars' hovered and pressed buttons.
    ICON_HOVER = "ui.icon_hover";
    ICON_PRESSED = "ui.icon_pressed";
    /// A table's header row in documentation.
    TABLE_HEADER = "ui.table_header";
    /// A data table's column header and row numbers (kit `Table`: CSV
    /// files, query results), and the lines between its cells.
    TABLE_GRID_HEADER = "ui.table_grid_header";
    TABLE_GRID = "ui.table_grid";
    /// An image viewer's checkerboard behind transparent pixels (D-532):
    /// its light and dark squares.
    CHECKER_LIGHT = "ui.checker_light";
    CHECKER_DARK = "ui.checker_dark";
    /// A popup's drop shadow.
    SHADOW = "ui.shadow";
    /// A larger popup's (Search Everywhere, Find Action) shadow.
    SHADOW_STRONG = "ui.shadow_strong";
    /// The dimming behind a modal dialog.
    SCRIM = "ui.scrim";
    /// Behind a video thumbnail's play mark (D-1137).
    MEDIA_BADGE = "ui.media_badge";
    /// Behind a gallery of pictures and videos shown over the window
    /// (D-1797942146): dark in every theme, as Quick Look's and Photos'.
    GALLERY_SCRIM = "ui.gallery_scrim";

    // ── Lines ──
    BORDER = "ui.border";
    /// Separators inside dialogs and lists.
    SEPARATOR = "ui.separator";
    /// Cards' and frames' borders, a selected tab's border.
    BORDER_STRONG = "ui.border_strong";
    /// Outlined buttons' and notifications' borders.
    POPUP_BORDER = "ui.popup_border";
    /// Menus' and popups' borders and the dividers inside them (D-1138).
    MENU_BORDER = "ui.menu_border";
    /// Lines in tooltips, icon bars and documentation popups.
    LINE = "ui.line";
    /// A control's 1 px border at rest (D-276).
    CONTROL_BORDER = "ui.control_border";
    /// Focus: a focused control's 2 px border (D-276).
    FOCUS_RING = "ui.focus_ring";

    // ── Text ──
    /// UI text in trees and lists (IntelliJ's New UI, D-112).
    UI_TEXT = "ui.text";
    /// Labels in dialogs and cards: a little softer than `ui.text`.
    UI_TEXT_LABEL = "ui.text_label";
    /// Secondary text (D-112).
    UI_TEXT_SECONDARY = "ui.text_secondary";
    /// Dimmed text: a notification's body, a flat button's.
    UI_TEXT_DIM = "ui.text_dim";
    /// Muted text: hints, empty states.
    UI_TEXT_MUTED = "ui.text_muted";
    /// Subtle text: times, notes.
    UI_TEXT_SUBTLE = "ui.text_subtle";
    /// The faintest text.
    UI_TEXT_FAINT = "ui.text_faint";
    /// Grey text: hints and paths in popups and tool windows.
    TEXT_MUTED = "ui.text_grey";
    /// Text and marks on the accent colour (a checked box's ✓).
    TEXT_ON_ACCENT = "ui.text_on_accent";
    DIRECTORY = "ui.directory";

    // ── Accent, selection and matches ──
    ACCENT = "ui.accent";
    /// Checked boxes, progress, drop targets, inline edits' outline.
    CHECKED = "ui.checked";
    /// Selection in lists and popups, with keyboard focus.
    SELECTION = "ui.selection";
    /// Selection without keyboard focus.
    SELECTION_INACTIVE = "ui.selection_inactive";
    /// A tree's selected row, focused and not; a menu's highlighted item.
    TREE_SELECTION = "ui.tree_selection";
    TREE_SELECTION_INACTIVE = "ui.tree_selection_inactive";
    /// The Git log's commits on the current branch, highlighted (S24).
    LOG_CURRENT_BRANCH = "ui.log_current_branch";
    /// A list's selected row in dialogs and popups (Settings, branches).
    LIST_SELECTION = "ui.list_selection";
    /// Tree indent guides (D-229).
    INDENT_GUIDE = "ui.indent_guide";
    /// A drop target's edge and fill in trees.
    DROP_EDGE = "ui.drop_edge";
    DROP_FILL = "ui.drop_fill";
    /// Speed search: the field when it matches and when it doesn't.
    SEARCH_MATCH = "ui.search_match";
    SEARCH_NO_MATCH = "ui.search_no_match";
    /// Matched characters' colour in speed search.
    MATCH_TEXT = "ui.match_text";
    /// A matched run's background and text (the branch popup's filter).
    MATCH_BACKGROUND = "ui.match_background";
    MATCH_FOREGROUND = "ui.match_foreground";
    /// Settings: a search hit's mark and its row.
    MATCH_MARK = "ui.match_mark";
    MATCH_ROW = "ui.match_row";

    // ── Status ──
    /// Errors: marks, a failed server, invalid fields' borders.
    ERROR = "ui.error";
    /// Error text in dialogs and menus.
    ERROR_TEXT = "ui.error_text";
    SUCCESS = "ui.success";
    WARNING = "ui.warning";
    /// Something waits for you (D-474): a chat's tab's dot and its state
    /// in a list while its agent needs an answer.
    ATTENTION = "ui.attention";
    /// Orange and blue status marks (intentions, keymap conflicts).
    NOTICE = "ui.notice";
    INFO = "ui.info";
    /// Green marks (intentions' "+", the run widget).
    POSITIVE = "ui.positive";
    /// Notifications over the editors (D-750, IntelliJ's banners): Safe
    /// Mode's warning, and a profile's information (a file in no
    /// project).
    BANNER_WARNING = "ui.banner_warning";
    BANNER_WARNING_BORDER = "ui.banner_warning_border";
    BANNER_INFO = "ui.banner_info";
    BANNER_INFO_BORDER = "ui.banner_info_border";
    LINK = "ui.link";
    /// Links in Settings, and hovered.
    LINK_BRIGHT = "ui.link_bright";
    LINK_BRIGHT_HOVER = "ui.link_bright_hover";
    /// Shimmering "working" text: its base and its glow.
    SHIMMER = "ui.shimmer";
    SHIMMER_GLOW = "ui.shimmer_glow";

    // ── Controls ──
    /// Buttons are glass (below), of these colors where a theme sets them
    /// and not the glass's own (`file::glass_from_buttons`).
    BUTTON = "button.background";
    BUTTON_HOVER = "button.hover";
    BUTTON_PRESSED = "button.pressed";
    BUTTON_BORDER = "button.border";
    BUTTON_HOVER_BORDER = "button.hover_border";
    BUTTON_TEXT = "button.text";
    BUTTON_DEFAULT = "button.default";
    BUTTON_DEFAULT_HOVER = "button.default_hover";
    BUTTON_DEFAULT_PRESSED = "button.default_pressed";
    BUTTON_DEFAULT_BORDER = "button.default_border";
    BUTTON_DEFAULT_TEXT = "button.default_text";
    BUTTON_DISABLED = "button.disabled";
    BUTTON_DISABLED_BORDER = "button.disabled_border";
    /// Glass (D-1798329864): its tint at rest, hovered and pressed (see-through),
    /// the default one's pressed, its rim's highlight, and the hairline
    /// around it. Pressed is lighter in a dark theme, darker in a light one.
    GLASS = "glass.background";
    GLASS_HOVER = "glass.hover";
    GLASS_PRESSED = "glass.pressed";
    GLASS_DEFAULT_PRESSED = "glass.default_pressed";
    GLASS_HIGHLIGHT = "glass.highlight";
    GLASS_OUTLINE = "glass.outline";
    /// Text fields.
    FIELD = "field.background";
    FIELD_BORDER = "field.border";
    /// A dark (recessed) text field's fill and border at rest: one that
    /// sits on a panel, as the Git log's "Branch or tag".
    FIELD_DARK = "field.dark_background";
    FIELD_DARK_BORDER = "field.dark_border";
    /// A text field's selection being renamed inline.
    INLINE_EDIT_SELECTION = "field.inline_selection";
    /// Checkboxes.
    CHECKBOX = "checkbox.background";
    CHECKBOX_BORDER = "checkbox.border";
    /// Checkboxes in lists (breakpoints).
    CHECKBOX_LIST = "checkbox.list_background";
    CHECKBOX_LIST_BORDER = "checkbox.list_border";
    /// A bookmark's mnemonic tag in the gutter (D-905).
    BOOKMARK_MNEMONIC = "bookmark.mnemonic_background";
    BOOKMARK_MNEMONIC_BORDER = "bookmark.mnemonic_border";
    /// Segmented controls.
    SEGMENTED_BORDER = "segmented.border";
    SEGMENTED_SELECTED = "segmented.selected";
    SEGMENTED_TEXT = "segmented.text";
    /// Tabs (kit `Tabs`, the agent's questions).
    TAB_SELECTED = "tabs.selected";
    TAB_SELECTED_BORDER = "tabs.selected_border";
    TAB_FOCUSED = "tabs.focused";
    TAB_FOCUSED_BORDER = "tabs.focused_border";
    TAB_HOVER = "tabs.hover";
    /// A search field's toggle (Match Case…) when on, and hovered.
    TOGGLE_ON = "search_field.toggle_on";
    TOGGLE_HOVER = "search_field.toggle_hover";
    /// Popup buttons: flat ones' hover tint and text, a bordered one's
    /// fill hovered and at rest.
    POPUP_BUTTON_TINT = "popup_button.flat_tint";
    POPUP_BUTTON_TEXT = "popup_button.flat_text";
    POPUP_BUTTON_TEXT_BRIGHT = "popup_button.flat_text_bright";
    POPUP_BUTTON_HOVER = "popup_button.hover";
    POPUP_BUTTON = "popup_button.background";
    /// Scrollbars' thumb, and while dragged or hovered.
    SCROLLBAR = "scrollbar.thumb";
    SCROLLBAR_ACTIVE = "scrollbar.thumb_active";
    /// Tool window stripes: a hovered and a selected button, a button's
    /// badge, and where a dragged button would land (recessed, D-435).
    STRIPE_HOVER = "stripe.hover";
    STRIPE_SELECTED = "stripe.selected";
    STRIPE_BADGE = "stripe.badge";
    STRIPE_DROP_SLOT = "stripe.drop_slot";
    /// The run widget: run and stop, at rest and pressed.
    RUN_GREEN = "run_widget.run";
    RUN_GREEN_PRESSED = "run_widget.run_pressed";
    RUN_RED = "run_widget.stop";
    RUN_RED_PRESSED = "run_widget.stop_pressed";

    // ── Editor ──
    /// The editor's default text, and text in controls (fields, lists,
    /// tables, popups).
    TEXT = "editor.text";
    /// Code's own colour where no token colours it (D-1079): the editor's
    /// lines and highlighted code elsewhere.
    CODE = "editor.code";
    CARET = "editor.caret";
    GUTTER = "editor.gutter";
    /// Blame annotations (D-662): a recent line's background (older ones
    /// fainter), and the hovered commit's lines.
    ANNOTATION_RECENT = "editor.annotation_recent";
    ANNOTATION_HOVER = "editor.annotation_hover";
    CURRENT_LINE = "editor.current_line";
    LINE_NUMBER = "editor.line_number";
    LINE_NUMBER_CURRENT = "editor.line_number_current";
    EDITOR_SELECTION = "editor.selection";
    /// The editor's selection while it or its window isn't focused (D-247).
    EDITOR_SELECTION_INACTIVE = "editor.selection_inactive";
    EDITOR_LINK = "editor.link";
    /// Uses of the symbol at the caret (D-586): reads, and writes.
    EDITOR_USAGE = "editor.usage";
    EDITOR_USAGE_WRITE = "editor.usage_write";
    /// An error's related places (S21): each place's background, and its
    /// label and the bracket joining them.
    EDITOR_RELATED = "editor.related";
    EDITOR_RELATED_TEXT = "editor.related_text";
    /// The caret line's blame drawn after it (D-1152): who, when, why.
    EDITOR_INLINE_BLAME = "editor.inline_blame";
    /// Whitespace shown, the right margin, and the line over a function
    /// (D-589).
    EDITOR_WHITESPACE = "editor.whitespace";
    EDITOR_RIGHT_MARGIN = "editor.right_margin";
    EDITOR_SEPARATOR = "editor.method_separator";
    INLAY_TEXT = "editor.inlay_text";
    INLAY_BACKGROUND = "editor.inlay_background";
    /// A table's markers over its columns and before its rows (D-1092):
    /// at rest, and hovered. Translucent, as IntelliJ's (dark grey and
    /// blue at 50/255, D-1095): where the bars' pieces meet they show
    /// lighter.
    TABLE_MARKER = "editor.table_marker";
    TABLE_MARKER_HOVER = "editor.table_marker_hover";
    /// Snippet stops: the current one and the others.
    SNIPPET_CURRENT = "editor.snippet_current";
    SNIPPET_STOP = "editor.snippet_stop";
    /// Error underlines and their marks on the scrollbar.
    EDITOR_ERROR = "editor.error";
    EDITOR_ERROR_STRIPE = "editor.error_stripe";
    /// The other severities' underlines (D-710), IntelliJ's: a warning's
    /// and its scrollbar mark, a weak warning's, a typo's and a grammar
    /// error's.
    EDITOR_WARNING = "editor.warning";
    EDITOR_WARNING_STRIPE = "editor.warning_stripe";
    EDITOR_WEAK_WARNING = "editor.weak_warning";
    EDITOR_TYPO = "editor.typo";
    EDITOR_GRAMMAR = "editor.grammar";
    /// A runtime error's underline and mark (D-629: a failed test's line),
    /// IntelliJ's `RUNTIME_ERROR`.
    EDITOR_RUNTIME_ERROR = "editor.runtime_error";
    EDITOR_RUNTIME_ERROR_STRIPE = "editor.runtime_error_stripe";
    /// A folded region's row.
    FOLD_ROW = "editor.fold_row";
    EDITOR_SCROLLBAR = "editor.scrollbar";
    MINIMAP_SLIDER = "editor.minimap_slider";
    MINIMAP_SLIDER_HOVER = "editor.minimap_slider_hover";
    /// Breakpoints, log points and the line execution stopped at.
    BREAKPOINT = "editor.breakpoint";
    BREAKPOINT_BORDER = "editor.breakpoint_border";
    BREAKPOINT_UNVERIFIED = "editor.breakpoint_unverified";
    /// A breakpoint while breakpoints are muted (IntelliJ's grey dot, S14).
    BREAKPOINT_MUTED = "editor.breakpoint_muted";
    LOGPOINT = "editor.logpoint";
    EXECUTION_LINE = "editor.execution_line";
    /// Values shown inline while debugging.
    DEBUG_VALUE = "editor.debug_value";
    /// An inline value that changed since the last stop (S22).
    DEBUG_VALUE_CHANGED = "editor.debug_value_changed";
    /// Bytes the Memory View shows changed since the last stop (S14).
    DEBUG_CHANGED = "editor.debug_changed";
    /// Changed lines in the gutter.
    CHANGE_ADDED = "editor.change_added";
    /// Coverage in the gutter (S14): lines run, partly run (a branch not
    /// taken), not run.
    COVERAGE_FULL = "editor.coverage_full";
    COVERAGE_PARTIAL = "editor.coverage_partial";
    COVERAGE_NONE = "editor.coverage_none";
    /// A variable's estimated lifetime in the gutter (S23): its bar.
    VARIABLE_LIFETIME = "editor.variable_lifetime";
    CHANGE_MODIFIED = "editor.change_modified";
    CHANGE_DELETED = "editor.change_deleted";
    /// Lines whose only change is whitespace (S19).
    CHANGE_WHITESPACE = "editor.change_whitespace";
    /// Rendered doc comments (D-215): text, the guide, code blocks.
    DOC_TEXT = "editor.doc_text";
    DOC_GUIDE = "editor.doc_guide";
    DOC_CODE = "editor.doc_code";
    /// Prose in documentation popups and the editor's floating message.
    POPUP_PROSE = "editor.popup_prose";
    /// The shadow under sticky lines, and under the floating message.
    EDITOR_SHADOW = "editor.shadow";
    EDITOR_POPUP_SHADOW = "editor.popup_shadow";
    /// Find in Files' matches.
    FIND_MATCH = "editor.find_match";

    // ── Version control ──
    // ── File colours (D-736), IntelliJ's: rows and tabs of files in a scope ──
    FILE_COLOR_BLUE = "file_colors.blue";
    FILE_COLOR_GREEN = "file_colors.green";
    FILE_COLOR_ORANGE = "file_colors.orange";
    FILE_COLOR_ROSE = "file_colors.rose";
    FILE_COLOR_VIOLET = "file_colors.violet";
    FILE_COLOR_YELLOW = "file_colors.yellow";
    FILE_COLOR_GRAY = "file_colors.gray";
    VCS_MODIFIED = "vcs.modified";
    VCS_ADDED = "vcs.added";
    VCS_DELETED = "vcs.deleted";
    VCS_UNTRACKED = "vcs.untracked";
    /// Ignored files (S15), IntelliJ's olive.
    VCS_IGNORED = "vcs.ignored";
    /// Files committed lately (S19: Highlight files changed recently).
    VCS_RECENT = "vcs.recent";
    VCS_CONFLICTED = "vcs.conflicted";
    /// The Git tool window's error banner.
    VCS_ERROR_BANNER = "vcs.error_banner";
    /// The log's graph lanes.
    GRAPH_1 = "vcs.graph_1";
    GRAPH_2 = "vcs.graph_2";
    GRAPH_3 = "vcs.graph_3";
    GRAPH_4 = "vcs.graph_4";
    GRAPH_5 = "vcs.graph_5";
    GRAPH_6 = "vcs.graph_6";
    GRAPH_7 = "vcs.graph_7";
    /// The log's ref labels: local and remote branches, tags (fill, text).
    REF_LOCAL = "vcs.ref_local";
    REF_LOCAL_TEXT = "vcs.ref_local_text";
    REF_REMOTE = "vcs.ref_remote";
    REF_REMOTE_TEXT = "vcs.ref_remote_text";
    REF_TAG = "vcs.ref_tag";
    REF_TAG_TEXT = "vcs.ref_tag_text";

    // ── Diff and merge ──
    DIFF_ADDED = "diff.added";
    DIFF_MODIFIED = "diff.modified";
    DIFF_DELETED = "diff.deleted";
    DIFF_ADDED_WORD = "diff.added_word";
    DIFF_MODIFIED_WORD = "diff.modified_word";
    DIFF_REMOVED_WORD = "diff.removed_word";
    DIFF_STRIPE_ADDED = "diff.stripe_added";
    DIFF_STRIPE_MODIFIED = "diff.stripe_modified";
    DIFF_STRIPE_DELETED = "diff.stripe_deleted";
    MERGE_DELETED = "diff.merge_deleted";
    MERGE_CONFLICT = "diff.conflict";
    MERGE_CONFLICT_WORD = "diff.conflict_word";
    MERGE_STRIPE_CONFLICT = "diff.stripe_conflict";

    // ── Pull requests ──
    /// A pull request's state, as GitHub colours it: its pill in the page's
    /// header, its icons in the timeline and the merge box.
    PR_OPEN = "pull_request.open";
    PR_DRAFT = "pull_request.draft";
    PR_MERGED = "pull_request.merged";
    PR_CLOSED = "pull_request.closed";
    /// The text on a state's pill.
    PR_PILL_TEXT = "pull_request.pill_text";
    /// A card's header strip and footer on the page (who and when, the
    /// merge button's row, Write and Preview): a shade off the page.
    PR_STRIP = "pull_request.strip";

    // ── Agents ──
    /// Lines added and removed in an agent's edits.
    AGENT_ADDED = "agent.added";
    AGENT_REMOVED = "agent.removed";
    /// A diff block's added and removed rows (fill, text).
    AGENT_DIFF_ADDED = "agent.diff_added";
    AGENT_DIFF_ADDED_TEXT = "agent.diff_added_text";
    AGENT_DIFF_REMOVED = "agent.diff_removed";
    AGENT_DIFF_REMOVED_TEXT = "agent.diff_removed_text";
    /// Files in the changes pane: new, modified.
    AGENT_FILE_NEW = "agent.file_new";
    AGENT_FILE_MODIFIED = "agent.file_modified";
    AGENT_FILE_DELETED = "agent.file_deleted";
    /// Question cards' controls: fields, their edge.
    AGENT_CONTROL_EDGE = "agent.control_edge";

    // ── Run consoles and the terminal ──
    CONSOLE_RED = "console.red";
    CONSOLE_GREY = "console.grey";
    CONSOLE_GREEN = "console.green";
    CONSOLE_LINK = "console.link";
    /// The Debug window's names: watches and variables.
    DEBUG_WATCH = "console.debug_watch";
    DEBUG_VARIABLE = "console.debug_variable";
    /// The run console's ANSI colours (IntelliJ's console's).
    CONSOLE_BLACK = "console.black";
    CONSOLE_ANSI_RED = "console.ansi_red";
    CONSOLE_ANSI_GREEN = "console.ansi_green";
    CONSOLE_YELLOW = "console.yellow";
    CONSOLE_BLUE = "console.blue";
    CONSOLE_MAGENTA = "console.magenta";
    CONSOLE_CYAN = "console.cyan";
    CONSOLE_WHITE = "console.white";
    CONSOLE_BRIGHT_BLACK = "console.bright_black";
    CONSOLE_BRIGHT_RED = "console.bright_red";
    CONSOLE_BRIGHT_GREEN = "console.bright_green";
    CONSOLE_BRIGHT_YELLOW = "console.bright_yellow";
    CONSOLE_BRIGHT_BLUE = "console.bright_blue";
    CONSOLE_BRIGHT_MAGENTA = "console.bright_magenta";
    CONSOLE_BRIGHT_CYAN = "console.bright_cyan";
    CONSOLE_BRIGHT_WHITE = "console.bright_white";
    /// The terminal: default text, hyperlinks' underline, and the ANSI
    /// colours.
    TERMINAL_FOREGROUND = "terminal.foreground";
    TERMINAL_LINK = "terminal.link";
    ANSI_BLACK = "terminal.black";
    ANSI_RED = "terminal.red";
    ANSI_GREEN = "terminal.green";
    ANSI_YELLOW = "terminal.yellow";
    ANSI_BLUE = "terminal.blue";
    ANSI_MAGENTA = "terminal.magenta";
    ANSI_CYAN = "terminal.cyan";
    ANSI_WHITE = "terminal.white";
    ANSI_BRIGHT_BLACK = "terminal.bright_black";
    ANSI_BRIGHT_RED = "terminal.bright_red";
    ANSI_BRIGHT_GREEN = "terminal.bright_green";
    ANSI_BRIGHT_YELLOW = "terminal.bright_yellow";
    ANSI_BRIGHT_BLUE = "terminal.bright_blue";
    ANSI_BRIGHT_MAGENTA = "terminal.bright_magenta";
    ANSI_BRIGHT_CYAN = "terminal.bright_cyan";
    ANSI_BRIGHT_WHITE = "terminal.bright_white";

    // ── Welcome screen (D-376) ──
    /// The recent projects' icons: a project's initials on one of these,
    /// chosen by its name.
    PROJECT_ICON_1 = "welcome.project_icon_1";
    PROJECT_ICON_2 = "welcome.project_icon_2";
    PROJECT_ICON_3 = "welcome.project_icon_3";
    PROJECT_ICON_4 = "welcome.project_icon_4";
    PROJECT_ICON_5 = "welcome.project_icon_5";
    PROJECT_ICON_6 = "welcome.project_icon_6";
    /// The initials on them.
    PROJECT_ICON_TEXT = "welcome.project_icon_text";

    // ── Diagrams in documents (D-384), as pele's colour variables ──
    /// Shapes (a flowchart's boxes, a sequence's actors), their outline
    /// and text.
    DIAGRAM_NODE = "diagram.node";
    DIAGRAM_NODE_BORDER = "diagram.node_border";
    DIAGRAM_TEXT = "diagram.text";
    /// Lines and arrows, and labels on them.
    DIAGRAM_LINE = "diagram.line";
    /// Groups (subgraphs, clusters).
    DIAGRAM_GROUP = "diagram.group";
    /// Notes, and their outline.
    DIAGRAM_NOTE = "diagram.note";
    DIAGRAM_NOTE_BORDER = "diagram.note_border";
    /// Emphasis (a second kind of shape, active states).
    DIAGRAM_ACCENT = "diagram.accent";
}

/// The 16 ANSI colours, in order.
pub const ANSI: [Token; 16] = [
    ANSI_BLACK,
    ANSI_RED,
    ANSI_GREEN,
    ANSI_YELLOW,
    ANSI_BLUE,
    ANSI_MAGENTA,
    ANSI_CYAN,
    ANSI_WHITE,
    ANSI_BRIGHT_BLACK,
    ANSI_BRIGHT_RED,
    ANSI_BRIGHT_GREEN,
    ANSI_BRIGHT_YELLOW,
    ANSI_BRIGHT_BLUE,
    ANSI_BRIGHT_MAGENTA,
    ANSI_BRIGHT_CYAN,
    ANSI_BRIGHT_WHITE,
];

/// The run console's 16 ANSI colours, in order.
pub const CONSOLE_ANSI: [Token; 16] = [
    CONSOLE_BLACK,
    CONSOLE_ANSI_RED,
    CONSOLE_ANSI_GREEN,
    CONSOLE_YELLOW,
    CONSOLE_BLUE,
    CONSOLE_MAGENTA,
    CONSOLE_CYAN,
    CONSOLE_WHITE,
    CONSOLE_BRIGHT_BLACK,
    CONSOLE_BRIGHT_RED,
    CONSOLE_BRIGHT_GREEN,
    CONSOLE_BRIGHT_YELLOW,
    CONSOLE_BRIGHT_BLUE,
    CONSOLE_BRIGHT_MAGENTA,
    CONSOLE_BRIGHT_CYAN,
    CONSOLE_BRIGHT_WHITE,
];

/// The welcome screen's project icon colours, in order.
pub const PROJECT_ICONS: [Token; 6] = [
    PROJECT_ICON_1,
    PROJECT_ICON_2,
    PROJECT_ICON_3,
    PROJECT_ICON_4,
    PROJECT_ICON_5,
    PROJECT_ICON_6,
];

/// The log graph's lane colours, in order.
pub const GRAPH: [Token; 7] = [
    GRAPH_1, GRAPH_2, GRAPH_3, GRAPH_4, GRAPH_5, GRAPH_6, GRAPH_7,
];
