//! Actions, keystrokes and the keymap (ADR 0002).
//!
//! A keystroke the keymap knows about becomes one or more [`Action`]s that
//! travel the responder chain (AppKit's action messages / IntelliJ's action
//! system). Unmapped keystrokes are delivered raw, for text input.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
#[cfg(not(target_arch = "wasm32"))]
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// A command, identified by name. Text/navigation commands use AppKit's
/// standard selector names; IDE commands are namespaced (`editor.…`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Action(pub Cow<'static, str>);

impl Action {
    pub const fn new(name: &'static str) -> Self {
        Self(Cow::Borrowed(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl PartialEq<&str> for Action {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// Standard actions. Names match AppKit selectors where one exists.
pub mod actions {
    use super::Action;

    pub const MOVE_UP: Action = Action::new("moveUp");
    pub const MOVE_DOWN: Action = Action::new("moveDown");
    pub const MOVE_LEFT: Action = Action::new("moveLeft");
    pub const MOVE_RIGHT: Action = Action::new("moveRight");
    pub const MOVE_WORD_LEFT: Action = Action::new("moveWordLeft");
    pub const MOVE_WORD_RIGHT: Action = Action::new("moveWordRight");
    pub const MOVE_TO_BEGINNING_OF_LINE: Action = Action::new("moveToBeginningOfLine");
    pub const MOVE_TO_END_OF_LINE: Action = Action::new("moveToEndOfLine");
    pub const MOVE_TO_BEGINNING_OF_DOCUMENT: Action = Action::new("moveToBeginningOfDocument");
    pub const MOVE_TO_END_OF_DOCUMENT: Action = Action::new("moveToEndOfDocument");
    pub const PAGE_UP: Action = Action::new("pageUp");
    pub const PAGE_DOWN: Action = Action::new("pageDown");

    pub const MOVE_UP_SEL: Action = Action::new("moveUpAndModifySelection");
    pub const MOVE_DOWN_SEL: Action = Action::new("moveDownAndModifySelection");
    pub const MOVE_LEFT_SEL: Action = Action::new("moveLeftAndModifySelection");
    pub const MOVE_RIGHT_SEL: Action = Action::new("moveRightAndModifySelection");
    pub const MOVE_WORD_LEFT_SEL: Action = Action::new("moveWordLeftAndModifySelection");
    pub const MOVE_WORD_RIGHT_SEL: Action = Action::new("moveWordRightAndModifySelection");
    pub const MOVE_TO_BEGINNING_OF_LINE_SEL: Action =
        Action::new("moveToBeginningOfLineAndModifySelection");
    pub const MOVE_TO_END_OF_LINE_SEL: Action = Action::new("moveToEndOfLineAndModifySelection");
    pub const MOVE_TO_BEGINNING_OF_DOCUMENT_SEL: Action =
        Action::new("moveToBeginningOfDocumentAndModifySelection");
    pub const MOVE_TO_END_OF_DOCUMENT_SEL: Action =
        Action::new("moveToEndOfDocumentAndModifySelection");
    pub const PAGE_UP_SEL: Action = Action::new("pageUpAndModifySelection");
    pub const PAGE_DOWN_SEL: Action = Action::new("pageDownAndModifySelection");

    pub const DELETE_BACKWARD: Action = Action::new("deleteBackward");
    pub const DELETE_FORWARD: Action = Action::new("deleteForward");
    pub const DELETE_WORD_BACKWARD: Action = Action::new("deleteWordBackward");
    pub const DELETE_WORD_FORWARD: Action = Action::new("deleteWordForward");
    /// The word moves and deletes in the other CamelHumps mode (S23,
    /// IntelliJ's `…InDifferentHumpsMode`): by humps when the setting is
    /// off, by whole words when it's on.
    pub const MOVE_WORD_LEFT_HUMPS: Action = Action::new("moveWordLeftInDifferentHumpsMode");
    pub const MOVE_WORD_RIGHT_HUMPS: Action = Action::new("moveWordRightInDifferentHumpsMode");
    pub const MOVE_WORD_LEFT_HUMPS_SEL: Action =
        Action::new("moveWordLeftInDifferentHumpsModeAndModifySelection");
    pub const MOVE_WORD_RIGHT_HUMPS_SEL: Action =
        Action::new("moveWordRightInDifferentHumpsModeAndModifySelection");
    pub const DELETE_WORD_BACKWARD_HUMPS: Action =
        Action::new("deleteWordBackwardInDifferentHumpsMode");
    pub const DELETE_WORD_FORWARD_HUMPS: Action =
        Action::new("deleteWordForwardInDifferentHumpsMode");
    pub const INSERT_NEWLINE: Action = Action::new("insertNewline");
    pub const INSERT_TAB: Action = Action::new("insertTab");
    pub const INSERT_BACKTAB: Action = Action::new("insertBacktab");
    pub const CANCEL: Action = Action::new("cancelOperation");

    pub const SELECT_ALL: Action = Action::new("selectAll");
    pub const COPY: Action = Action::new("copy");
    pub const CUT: Action = Action::new("cut");
    pub const PASTE: Action = Action::new("paste");
    pub const UNDO: Action = Action::new("undo");
    pub const REDO: Action = Action::new("redo");

    pub const SAVE_ALL: Action = Action::new("file.saveAll");
    pub const DUPLICATE_LINE: Action = Action::new("editor.duplicateLine");
    pub const DELETE_LINE: Action = Action::new("editor.deleteLine");
    // Editing essentials (D-251), IntelliJ's CommentByLineComment,
    // CommentByBlockComment, MoveLineUp/Down, MoveStatementUp/Down,
    // EditorJoinLines, EditorToggleCase, EditorSelectWord,
    // EditorUnSelectWord, RecentFiles, ToggleBookmark, ShowBookmarks.
    pub const COMMENT_LINE: Action = Action::new("editor.commentWithLineComment");
    pub const COMMENT_BLOCK: Action = Action::new("editor.commentWithBlockComment");
    pub const MOVE_LINE_UP: Action = Action::new("editor.moveLineUp");
    pub const MOVE_LINE_DOWN: Action = Action::new("editor.moveLineDown");
    /// Handled by whoever has the syntax tree (the workbench).
    pub const MOVE_STATEMENT_UP: Action = Action::new("editor.moveStatementUp");
    pub const MOVE_STATEMENT_DOWN: Action = Action::new("editor.moveStatementDown");
    pub const JOIN_LINES: Action = Action::new("editor.joinLines");
    /// Edit ▸ Fill Paragraph (D-680): the paragraph at the caret wrapped
    /// at the right margin.
    pub const FILL_PARAGRAPH: Action = Action::new("editor.fillParagraph");
    pub const TOGGLE_CASE: Action = Action::new("editor.toggleCase");
    pub const EXTEND_SELECTION: Action = Action::new("editor.extendSelection");
    pub const SHRINK_SELECTION: Action = Action::new("editor.shrinkSelection");
    pub const RECENT_FILES: Action = Action::new("ide.recentFiles");
    pub const TOGGLE_BOOKMARK: Action = Action::new("editor.toggleBookmark");
    pub const SHOW_BOOKMARKS: Action = Action::new("ide.showBookmarks");
    /// Mnemonic bookmarks (D-905), IntelliJ's: ⌥F3 names the caret line's
    /// bookmark; ⌃N goes to bookmark N, ⇧⌃N toggles it on the caret line.
    pub const TOGGLE_BOOKMARK_MNEMONIC: Action = Action::new("editor.toggleBookmarkWithMnemonic");
    /// S19, IntelliJ's: Edit Bookmark Description…, Next and Previous
    /// Bookmark, and Bookmark Open Tabs.
    pub const EDIT_BOOKMARK: Action = Action::new("editor.editBookmark");
    pub const NEXT_BOOKMARK: Action = Action::new("ide.gotoNextBookmark");
    pub const PREVIOUS_BOOKMARK: Action = Action::new("ide.gotoPreviousBookmark");
    pub const BOOKMARK_OPEN_TABS: Action = Action::new("ide.bookmarkOpenTabs");
    pub const GOTO_BOOKMARK: [Action; 10] = [
        Action::new("ide.gotoBookmark0"),
        Action::new("ide.gotoBookmark1"),
        Action::new("ide.gotoBookmark2"),
        Action::new("ide.gotoBookmark3"),
        Action::new("ide.gotoBookmark4"),
        Action::new("ide.gotoBookmark5"),
        Action::new("ide.gotoBookmark6"),
        Action::new("ide.gotoBookmark7"),
        Action::new("ide.gotoBookmark8"),
        Action::new("ide.gotoBookmark9"),
    ];
    pub const TOGGLE_NUMBERED_BOOKMARK: [Action; 10] = [
        Action::new("editor.toggleBookmark0"),
        Action::new("editor.toggleBookmark1"),
        Action::new("editor.toggleBookmark2"),
        Action::new("editor.toggleBookmark3"),
        Action::new("editor.toggleBookmark4"),
        Action::new("editor.toggleBookmark5"),
        Action::new("editor.toggleBookmark6"),
        Action::new("editor.toggleBookmark7"),
        Action::new("editor.toggleBookmark8"),
        Action::new("editor.toggleBookmark9"),
    ];
    // Multiple carets (D-211), IntelliJ's actions.
    pub const ADD_NEXT_OCCURRENCE: Action = Action::new("editor.selectNextOccurrence");
    pub const UNSELECT_OCCURRENCE: Action = Action::new("editor.unselectPreviousOccurrence");
    pub const SELECT_ALL_OCCURRENCES: Action = Action::new("editor.selectAllOccurrences");
    pub const CARETS_TO_LINE_ENDS: Action = Action::new("editor.addCaretsToLineEnds");
    pub const CLONE_CARET_ABOVE: Action = Action::new("editor.cloneCaretAbove");
    pub const CLONE_CARET_BELOW: Action = Action::new("editor.cloneCaretBelow");
    pub const COLUMN_MODE: Action = Action::new("editor.toggleColumnMode");
    /// Soft wrap in this editor (D-217), IntelliJ's EditorToggleUseSoftWraps.
    pub const TOGGLE_SOFT_WRAP: Action = Action::new("editor.toggleSoftWrap");
    // Folding (D-212), IntelliJ's ExpandRegion, CollapseRegion,
    // ExpandAllRegions, CollapseAllRegions.
    pub const EXPAND_REGION: Action = Action::new("editor.expandRegion");
    pub const COLLAPSE_REGION: Action = Action::new("editor.collapseRegion");
    pub const EXPAND_ALL_REGIONS: Action = Action::new("editor.expandAllRegions");
    pub const COLLAPSE_ALL_REGIONS: Action = Action::new("editor.collapseAllRegions");
    // Rendered doc comments (D-215), IntelliJ's ToggleRenderedDocPresentation.
    pub const TOGGLE_RENDERED_DOC: Action = Action::new("editor.toggleRenderedDoc");
    pub const TOGGLE_ALL_RENDERED_DOCS: Action = Action::new("editor.toggleRenderedDocs");
    pub const EXPAND_ALL: Action = Action::new("tree.expandAll");
    pub const COLLAPSE_ALL: Action = Action::new("tree.collapseAll");
    pub const FLASH_REPAINTS: Action = Action::new("debug.flashRepaints");
    pub const FIND_ACTION: Action = Action::new("ide.findAction");
    /// ⇧⇧ (D-081). The window opens it through its delegate.
    pub const SEARCH_EVERYWHERE: Action = Action::new("ide.searchEverywhere");
    /// ⌃⌃ (D-618): IntelliJ's Run Anything.
    pub const RUN_ANYTHING: Action = Action::new("ide.runAnything");
    pub const GOTO_FILE: Action = Action::new("ide.gotoFile");
    pub const GOTO_CLASS: Action = Action::new("ide.gotoClass");
    pub const GOTO_SYMBOL: Action = Action::new("ide.gotoSymbol");
    /// The active file's structure in a popup (D-218), IntelliJ's
    /// FileStructurePopup.
    pub const FILE_STRUCTURE: Action = Action::new("ide.fileStructure");
    /// Code navigation (D-082); handled by whoever knows the language.
    pub const GOTO_DECLARATION: Action = Action::new("editor.gotoDeclaration");
    pub const GOTO_IMPLEMENTATION: Action = Action::new("editor.gotoImplementation");
    pub const GOTO_TYPE_DECLARATION: Action = Action::new("editor.gotoTypeDeclaration");
    /// What the member at the caret implements or overrides (D-482).
    pub const GOTO_SUPER_METHOD: Action = Action::new("editor.gotoSuperMethod");
    /// F2 / ⇧F2: the caret to the next or previous problem in the file,
    /// its message shown there (D-584), IntelliJ's GotoNextError.
    pub const NEXT_ERROR: Action = Action::new("editor.gotoNextError");
    pub const PREVIOUS_ERROR: Action = Action::new("editor.gotoPreviousError");
    pub const NAVIGATE_BACK: Action = Action::new("ide.back");
    pub const NAVIGATE_FORWARD: Action = Action::new("ide.forward");
    /// ⇧⌘⌫: where you last edited, then the edit before (D-585),
    /// IntelliJ's JumpToLastChange; Next Edit Location goes the other way.
    pub const LAST_EDIT_LOCATION: Action = Action::new("ide.lastEditLocation");
    pub const NEXT_EDIT_LOCATION: Action = Action::new("ide.nextEditLocation");
    /// ⌃Space (D-083).
    pub const CODE_COMPLETION: Action = Action::new("editor.completeCode");
    /// ⌘P (D-090).
    pub const PARAMETER_INFO: Action = Action::new("editor.parameterInfo");
    /// ⌥F7: the usages of the symbol at the caret, in the Find tool
    /// window (D-099).
    pub const FIND_USAGES: Action = Action::new("editor.findUsages");
    /// ⌥⌘F7: the usages of the symbol at the caret, in a popup (D-098).
    pub const SHOW_USAGES: Action = Action::new("editor.showUsages");
    /// Find and replace in the file (D-115).
    pub const FIND: Action = Action::new("editor.find");
    pub const REPLACE: Action = Action::new("editor.replace");
    pub const FIND_NEXT: Action = Action::new("editor.findNext");
    pub const FIND_PREVIOUS: Action = Action::new("editor.findPrevious");
    /// ⌘⇧F: Find in Files (IntelliJ's Find in Path, D-116).
    pub const FIND_IN_FILES: Action = Action::new("ide.findInPath");
    pub const REPLACE_IN_FILES: Action = Action::new("ide.replaceInPath");
    /// Window ▸ Background Tasks: the running tasks' popup (IntelliJ's
    /// `ShowProcessWindow`, D-118).
    pub const SHOW_BACKGROUND_TASKS: Action = Action::new("ide.showBackgroundTasks");
    /// ⌥⌘L: Reformat Code (IntelliJ's `ReformatCode`, D-124).
    pub const REFORMAT_CODE: Action = Action::new("editor.reformatCode");
    /// Window ▸ Language Services: the language servers' popup, and
    /// restarting them all (D-123).
    pub const SHOW_LANGUAGE_SERVICES: Action = Action::new("ide.showLanguageServices");
    pub const RESTART_LANGUAGE_SERVERS: Action = Action::new("ide.restartLanguageServers");
    /// Editor splits (D-107): the current file again beside or below.
    pub const SPLIT_RIGHT: Action = Action::new("editor.splitRight");
    /// Window ▸ Zoom (D-358): animated by the host, as a title bar
    /// double-click is.
    pub const WINDOW_ZOOM: Action = Action::new("window.zoom");
    pub const SPLIT_DOWN: Action = Action::new("editor.splitDown");
    /// Close the current group (its tabs stay open in the others).
    pub const UNSPLIT: Action = Action::new("editor.unsplit");
    /// ⌥⇥: focus the next group.
    pub const NEXT_SPLITTER: Action = Action::new("editor.nextSplitter");
    /// ⇧F6: rename the symbol at the caret everywhere, in place (D-097).
    pub const RENAME: Action = Action::new("refactoring.rename");
    /// ⌃T, ⌘N, ⌥⌘V, ⌥⌘C, ⌥⌘M and ⌥⌘N (D-597): IntelliJ's Refactor This,
    /// Generate, Introduce Variable, Introduce Constant, Extract Method and
    /// Inline, over the language server's code actions.
    pub const REFACTOR_THIS: Action = Action::new("refactoring.refactorThis");
    pub const GENERATE: Action = Action::new("editor.generate");
    pub const EXTRACT_VARIABLE: Action = Action::new("refactoring.introduceVariable");
    pub const EXTRACT_CONSTANT: Action = Action::new("refactoring.introduceConstant");
    /// Refactor ▸ Introduce Parameter… (⌥⌘P, D-912).
    pub const INTRODUCE_PARAMETER: Action = Action::new("refactoring.introduceParameter");
    pub const EXTRACT_METHOD: Action = Action::new("refactoring.extractMethod");
    pub const INLINE: Action = Action::new("refactoring.inline");
    /// ⌘F6 (D-603): IntelliJ's ChangeSignature.
    pub const CHANGE_SIGNATURE: Action = Action::new("refactoring.changeSignature");
    /// F6 (D-604): IntelliJ's Move.
    pub const MOVE: Action = Action::new("refactoring.move");
    /// ⌥Enter: fixes and refactorings at the caret (D-095).
    pub const SHOW_INTENTION_ACTIONS: Action = Action::new("editor.showIntentionActions");
    /// ⌥⌘T: put the selected lines in an if, a loop, a try… (D-507).
    pub const SURROUND_WITH: Action = Action::new("editor.surroundWith");
    /// Tab after a live template's abbreviation expands it (D-627);
    /// elsewhere Tab is Tab.
    pub const EXPAND_LIVE_TEMPLATE: Action = Action::new("editor.expandLiveTemplateByTab");
    /// Enter after an abbreviation whose template expands with Enter
    /// (D-643); else Enter goes on to the editor.
    pub const EXPAND_LIVE_TEMPLATE_ENTER: Action = Action::new("editor.expandLiveTemplateByEnter");
    /// ⌘J: the live templates that apply at the caret (D-627).
    pub const INSERT_LIVE_TEMPLATE: Action = Action::new("editor.insertLiveTemplate");
    /// ⌥⌘J: the selection in a live template's `$SELECTION$` (D-627).
    pub const SURROUND_WITH_LIVE_TEMPLATE: Action = Action::new("editor.surroundWithLiveTemplate");
    /// The selection as a new live template, in Settings (D-628).
    pub const SAVE_AS_LIVE_TEMPLATE: Action = Action::new("editor.saveAsLiveTemplate");
    /// ⇧⌘⌦: remove the statement around the caret, keeping its body
    /// (D-507).
    pub const UNWRAP: Action = Action::new("editor.unwrap");
    /// F1 (D-085).
    pub const QUICK_DOCUMENTATION: Action = Action::new("editor.quickDocumentation");
    pub const PROJECT_TOOL_WINDOW: Action = Action::new("toolwindow.project");
    // The rest of S1 (D-587), IntelliJ's EditorStartNewLine,
    // EditorStartNewLineBefore, EditorCompleteStatement, EditorMatchBrace,
    // EditorCodeBlockStart/End, MoveElementLeft/Right, EditorPasteSimple,
    // PasteMultiple, VcsShowNext/PrevChangeMarker, MethodDown/Up,
    // ReopenClosedTab, PinActiveTab, RecentLocations.
    pub const START_NEW_LINE: Action = Action::new("editor.startNewLine");
    pub const START_NEW_LINE_BEFORE: Action = Action::new("editor.startNewLineBefore");
    pub const COMPLETE_STATEMENT: Action = Action::new("editor.completeStatement");
    pub const MATCH_BRACE: Action = Action::new("editor.matchBrace");
    pub const CODE_BLOCK_START: Action = Action::new("editor.codeBlockStart");
    pub const CODE_BLOCK_END: Action = Action::new("editor.codeBlockEnd");
    pub const MOVE_ELEMENT_LEFT: Action = Action::new("editor.moveElementLeft");
    pub const MOVE_ELEMENT_RIGHT: Action = Action::new("editor.moveElementRight");
    pub const PASTE_PLAIN: Action = Action::new("editor.pasteSimple");
    /// S19's editing actions: IntelliJ's EditorTranspose, SortLines,
    /// ReverseLines, AutoIndentLines, FindWordAtCaret, EditorScrollToCenter,
    /// EditorMoveToPageTop/Bottom (and with selection), Editor{Forward,
    /// Backward}Paragraph (and with selection).
    pub const TRANSPOSE: Action = Action::new("editor.transpose");
    /// Quit (⌘Q, S19): an action, so a window can ask first (Confirm
    /// Exit); one that doesn't take it quits at once.
    pub const QUIT: Action = Action::new("app.quit");
    pub const SORT_LINES: Action = Action::new("editor.sortLines");
    pub const REVERSE_LINES: Action = Action::new("editor.reverseLines");
    pub const AUTO_INDENT_LINES: Action = Action::new("editor.autoIndentLines");
    pub const FIND_WORD_AT_CARET: Action = Action::new("editor.findWordAtCaret");
    pub const SCROLL_TO_CENTER: Action = Action::new("editor.scrollToCenter");
    pub const CARET_TO_PAGE_TOP: Action = Action::new("editor.moveToPageTop");
    pub const CARET_TO_PAGE_BOTTOM: Action = Action::new("editor.moveToPageBottom");
    pub const CARET_TO_PAGE_TOP_SEL: Action = Action::new("editor.moveToPageTopWithSelection");
    pub const CARET_TO_PAGE_BOTTOM_SEL: Action =
        Action::new("editor.moveToPageBottomWithSelection");
    pub const NEXT_PARAGRAPH: Action = Action::new("editor.forwardParagraph");
    pub const PREVIOUS_PARAGRAPH: Action = Action::new("editor.backwardParagraph");
    pub const NEXT_PARAGRAPH_SEL: Action = Action::new("editor.forwardParagraphWithSelection");
    pub const PREVIOUS_PARAGRAPH_SEL: Action = Action::new("editor.backwardParagraphWithSelection");
    /// Folding (S19): IntelliJ's ExpandRegionRecursively,
    /// CollapseRegionRecursively, ExpandDocComments, CollapseDocComments,
    /// ExpandToLevel1..5 and ExpandAllToLevel1..5.
    pub const EXPAND_RECURSIVELY: Action = Action::new("editor.expandRegionRecursively");
    pub const COLLAPSE_RECURSIVELY: Action = Action::new("editor.collapseRegionRecursively");
    pub const EXPAND_DOC_COMMENTS: Action = Action::new("editor.expandDocComments");
    pub const COLLAPSE_DOC_COMMENTS: Action = Action::new("editor.collapseDocComments");
    pub const EXPAND_TO_LEVEL: [Action; 5] = [
        Action::new("editor.expandToLevel1"),
        Action::new("editor.expandToLevel2"),
        Action::new("editor.expandToLevel3"),
        Action::new("editor.expandToLevel4"),
        Action::new("editor.expandToLevel5"),
    ];
    pub const EXPAND_ALL_TO_LEVEL: [Action; 5] = [
        Action::new("editor.expandAllToLevel1"),
        Action::new("editor.expandAllToLevel2"),
        Action::new("editor.expandAllToLevel3"),
        Action::new("editor.expandAllToLevel4"),
        Action::new("editor.expandAllToLevel5"),
    ];
    /// Handled by the workbench: a popup of what was copied.
    pub const PASTE_FROM_HISTORY: Action = Action::new("editor.pasteFromHistory");
    pub const NEXT_CHANGE: Action = Action::new("editor.nextChange");
    /// Focus Gutter (S21, IntelliJ's accessibility action): the keyboard
    /// moves among the gutter's icons.
    pub const FOCUS_GUTTER: Action = Action::new("editor.focusGutter");
    pub const PREVIOUS_CHANGE: Action = Action::new("editor.previousChange");
    /// Handled by whoever has the syntax tree (the workbench).
    pub const METHOD_DOWN: Action = Action::new("editor.methodDown");
    pub const METHOD_UP: Action = Action::new("editor.methodUp");
    pub const REOPEN_CLOSED_TAB: Action = Action::new("ide.reopenClosedTab");
    pub const PIN_TAB: Action = Action::new("editor.pinTab");
    pub const RECENT_LOCATIONS: Action = Action::new("ide.recentLocations");
    /// The editors' font size, zoomed (D-589): IntelliJ's
    /// EditorIncreaseFontSize, EditorDecreaseFontSize, EditorResetFontSize.
    /// Folding a selection and custom regions (D-590): IntelliJ's
    /// CollapseSelection and GotoCustomRegion (the workbench's list).
    pub const COLLAPSE_SELECTION: Action = Action::new("editor.collapseSelection");
    pub const GOTO_CUSTOM_REGION: Action = Action::new("editor.gotoCustomRegion");
    /// Zoom IDE (D-591): the whole UI a step bigger or smaller, or back.
    pub const ZOOM_IDE_IN: Action = Action::new("ide.zoomIn");
    pub const ZOOM_IDE_OUT: Action = Action::new("ide.zoomOut");
    pub const ZOOM_IDE_RESET: Action = Action::new("ide.zoomReset");
    /// ⌃⌥O and ⌥⇧⌘L (D-593): IntelliJ's OptimizeImports and
    /// ShowReformatFileDialog.
    pub const OPTIMIZE_IMPORTS: Action = Action::new("editor.optimizeImports");
    /// ⌃⇧P and ⌥Space (D-595): IntelliJ's ExpressionTypeInfo and
    /// QuickImplementations (Quick Definition).
    pub const TYPE_INFO: Action = Action::new("editor.expressionTypeInfo");
    pub const QUICK_DEFINITION: Action = Action::new("editor.quickDefinition");
    /// ⌘F1 (D-598): IntelliJ's ShowErrorDescription.
    pub const ERROR_DESCRIPTION: Action = Action::new("editor.showErrorDescription");
    /// ⌃⌥H (D-596): IntelliJ's CallHierarchy.
    pub const CALL_HIERARCHY: Action = Action::new("editor.callHierarchy");
    pub const REFORMAT_FILE: Action = Action::new("editor.reformatFile");
    /// Code ▸ Inspect Code…, Code Cleanup…, Silent Code Cleanup and Run
    /// Inspection by Name… (⌥⇧⌘I; D-712, D-713).
    pub const INSPECT_CODE: Action = Action::new("ide.inspectCode");
    /// Results `oxide inspect` wrote, opened (S21).
    pub const VIEW_OFFLINE_INSPECTIONS: Action = Action::new("ide.viewOfflineInspections");
    pub const CODE_CLEANUP: Action = Action::new("ide.codeCleanup");
    pub const SILENT_CLEANUP: Action = Action::new("ide.silentCodeCleanup");
    pub const RUN_INSPECTION: Action = Action::new("ide.runInspection");
    pub const INCREASE_FONT_SIZE: Action = Action::new("editor.increaseFontSize");
    pub const DECREASE_FONT_SIZE: Action = Action::new("editor.decreaseFontSize");
    pub const RESET_FONT_SIZE: Action = Action::new("editor.resetFontSize");
}

/// A key plus modifiers, e.g. `cmd+shift+z`. `key` is the base key, without
/// modifiers applied: a lowercase character or a named key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keystroke {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

fn named(key: &NamedKey) -> Option<&'static str> {
    Some(match key {
        NamedKey::ArrowUp => "up",
        NamedKey::ArrowDown => "down",
        NamedKey::ArrowLeft => "left",
        NamedKey::ArrowRight => "right",
        NamedKey::Home => "home",
        NamedKey::End => "end",
        NamedKey::PageUp => "pageup",
        NamedKey::PageDown => "pagedown",
        NamedKey::Backspace => "backspace",
        NamedKey::Delete => "delete",
        NamedKey::Enter => "enter",
        NamedKey::Tab => "tab",
        NamedKey::Escape => "escape",
        NamedKey::Space => "space",
        NamedKey::F1 => "f1",
        NamedKey::F2 => "f2",
        NamedKey::F3 => "f3",
        NamedKey::F4 => "f4",
        NamedKey::F5 => "f5",
        NamedKey::F6 => "f6",
        NamedKey::F7 => "f7",
        NamedKey::F8 => "f8",
        NamedKey::F9 => "f9",
        NamedKey::F10 => "f10",
        NamedKey::F11 => "f11",
        NamedKey::F12 => "f12",
        _ => return None,
    })
}

impl Keystroke {
    /// From a winit key press, using the key without modifiers so that
    /// e.g. Shift+Z gives `shift+z`, not `shift+Z`.
    pub fn from_event(event: &KeyEvent, mods: ModifiersState) -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let key = event.key_without_modifiers();
        #[cfg(target_arch = "wasm32")]
        let key = event.logical_key.clone();
        Self::from_key(&key, mods)
    }

    pub fn from_key(key: &Key, mods: ModifiersState) -> Option<Self> {
        let key = match key {
            Key::Named(n) => named(n)?.to_string(),
            Key::Character(c) => c.to_lowercase(),
            _ => return None,
        };
        Some(Self {
            cmd: mods.super_key(),
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            shift: mods.shift_key(),
            key,
        })
    }

    /// Parse `"cmd+shift+z"`, `"alt+left"`, `"enter"` (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        let mut k = Self {
            cmd: false,
            ctrl: false,
            alt: false,
            shift: false,
            key: String::new(),
        };
        let parts: Vec<String> = s.split('+').map(|p| p.trim().to_lowercase()).collect();
        let (key, mods) = parts.split_last()?;
        for m in mods {
            match m.as_str() {
                "cmd" | "meta" | "super" => k.cmd = true,
                "ctrl" | "control" => k.ctrl = true,
                "alt" | "option" | "opt" => k.alt = true,
                "shift" => k.shift = true,
                _ => return None,
            }
        }
        // `cmd++` style is ambiguous; write `cmd+plus` / `cmd+=` instead.
        k.key = match key.as_str() {
            "" => return None,
            "plus" => "+".into(),
            "minus" => "-".into(),
            other => other.into(),
        };
        Some(k)
    }

    /// A printable character with no Cmd/Ctrl: text, never a command.
    pub fn is_text(&self) -> bool {
        !self.cmd && !self.ctrl && self.key.chars().count() == 1
    }
}

impl Keystroke {
    /// macOS menu notation: `⌃⌥⇧⌘D`, `⌥←`, `⌘⌫`.
    pub fn display_mac(&self) -> String {
        let mut s = String::new();
        for (on, sym) in [
            (self.ctrl, '⌃'),
            (self.alt, '⌥'),
            (self.shift, '⇧'),
            (self.cmd, '⌘'),
        ] {
            if on {
                s.push(sym);
            }
        }
        let key = match self.key.as_str() {
            "up" => "↑",
            "down" => "↓",
            "left" => "←",
            "right" => "→",
            "home" => "↖",
            "end" => "↘",
            "pageup" => "⇞",
            "pagedown" => "⇟",
            "backspace" => "⌫",
            "delete" => "⌦",
            "enter" => "↩",
            "tab" => "⇥",
            "escape" => "⎋",
            "space" => "Space",
            // Double-modifier gestures (S19): a modifier pressed and
            // released twice.
            "double-shift" => "⇧⇧",
            "double-ctrl" => "⌃⌃",
            "double-alt" => "⌥⌥",
            "double-cmd" => "⌘⌘",
            other => {
                s.push_str(&other.to_uppercase());
                return s;
            }
        };
        s.push_str(key);
        s
    }
}

impl fmt::Display for Keystroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "ctrl+"),
            (self.alt, "alt+"),
            (self.shift, "shift+"),
            (self.cmd, "cmd+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// A shortcut: one keystroke, or two in a row (a two-stroke shortcut,
/// IntelliJ's "second stroke": `cmd+k, cmd+c`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub first: Keystroke,
    pub second: Option<Keystroke>,
}

impl Shortcut {
    /// `"cmd+k"`, or two strokes apart by a comma: `"cmd+k, cmd+c"`. A
    /// comma right after `+` is a key (`"alt+shift+,"`), not the break.
    pub fn parse(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        let split = (1..bytes.len()).find(|&i| bytes[i] == b',' && bytes[i - 1] != b'+');
        let Some(i) = split else {
            return Some(Keystroke::parse(s)?.into());
        };
        let second = &s[i + 1..];
        if second.trim().is_empty() || Shortcut::parse(second)?.second.is_some() {
            return None;
        }
        Some(Self {
            first: Keystroke::parse(&s[..i])?,
            second: Some(Keystroke::parse(second)?),
        })
    }

    /// macOS menu notation, IntelliJ's for two strokes: `⌘K, ⌘C`.
    pub fn display_mac(&self) -> String {
        match &self.second {
            Some(k) => format!("{}, {}", self.first.display_mac(), k.display_mac()),
            None => self.first.display_mac(),
        }
    }
}

impl From<Keystroke> for Shortcut {
    fn from(first: Keystroke) -> Self {
        Self {
            first,
            second: None,
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.second {
            Some(k) => write!(f, "{}, {k}", self.first),
            None => write!(f, "{}", self.first),
        }
    }
}

/// What a key press means, given the keymap and a first stroke waiting
/// ([`Keymap::resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    /// Actions to try in order (none: the key isn't a command).
    Actions(Vec<Action>),
    /// The first stroke of a two-stroke shortcut: waiting for the second.
    Waiting,
    /// A second stroke that finishes nothing (or Escape): dropped.
    Dropped,
}

/// A mouse shortcut (S21, IntelliJ's): a click with modifiers held (once
/// or twice), the middle button, or the back and forward buttons.
/// Written `alt+shift+click`, `cmd+double-click`, `middle-click`,
/// `back`, `forward`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MouseShortcut {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// `click`, `double-click`, `middle-click`, `back` or `forward`.
    pub gesture: String,
}

impl MouseShortcut {
    pub fn parse(s: &str) -> Option<MouseShortcut> {
        let mut m = MouseShortcut {
            cmd: false,
            ctrl: false,
            alt: false,
            shift: false,
            gesture: String::new(),
        };
        let parts: Vec<&str> = s.trim().split('+').map(str::trim).collect();
        let (last, mods) = parts.split_last()?;
        for p in mods {
            match *p {
                "cmd" => m.cmd = true,
                "ctrl" => m.ctrl = true,
                "alt" => m.alt = true,
                "shift" => m.shift = true,
                _ => return None,
            }
        }
        if !matches!(
            *last,
            "click" | "double-click" | "middle-click" | "back" | "forward"
        ) {
            return None;
        }
        m.gesture = last.to_string();
        // A plain click is the mouse's own.
        if matches!(*last, "click" | "double-click") && !(m.cmd || m.ctrl || m.alt || m.shift) {
            return None;
        }
        Some(m)
    }

    /// From a press: its button, the modifiers held and the click count.
    pub fn from_press(
        button: winit::event::MouseButton,
        mods: ModifiersState,
        count: u8,
    ) -> Option<MouseShortcut> {
        use winit::event::MouseButton as B;
        let gesture = match (button, count) {
            (B::Left, 1) => "click",
            (B::Left, 2) => "double-click",
            (B::Middle, _) => "middle-click",
            (B::Back, _) => "back",
            (B::Forward, _) => "forward",
            _ => return None,
        };
        let m = MouseShortcut {
            cmd: mods.super_key(),
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            shift: mods.shift_key(),
            gesture: gesture.into(),
        };
        // A plain click (or double-click) is never one.
        if matches!(gesture, "click" | "double-click") && !(m.cmd || m.ctrl || m.alt || m.shift) {
            return None;
        }
        Some(m)
    }

    /// Whether it's a click (the caret goes where it was first).
    pub fn is_click(&self) -> bool {
        matches!(
            self.gesture.as_str(),
            "click" | "double-click" | "middle-click"
        )
    }

    /// As macOS shows it: `⌥⇧Click`, `Middle Click`, `Back Button`.
    pub fn display_mac(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push('⌃');
        }
        if self.alt {
            s.push('⌥');
        }
        if self.shift {
            s.push('⇧');
        }
        if self.cmd {
            s.push('⌘');
        }
        s.push_str(match self.gesture.as_str() {
            "click" => "Click",
            "double-click" => "Double Click",
            "middle-click" => "Middle Click",
            "back" => "Back Button",
            _ => "Forward Button",
        });
        s
    }
}

impl std::fmt::Display for MouseShortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, n) in [
            (self.cmd, "cmd"),
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.shift, "shift"),
        ] {
            if on {
                write!(f, "{n}+")?;
            }
        }
        f.write_str(&self.gesture)
    }
}

/// Keystroke → actions, tried in order until one is handled; and
/// two-stroke shortcuts; and mouse shortcuts (S21).
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    bindings: HashMap<Keystroke, Vec<Action>>,
    chords: HashMap<(Keystroke, Keystroke), Vec<Action>>,
    mouse: HashMap<MouseShortcut, Vec<Action>>,
}

impl Keymap {
    /// Bind a shortcut: one keystroke, or two (`"cmd+k, cmd+c"`).
    pub fn bind(&mut self, keystroke: &str, action: Action) {
        let k = Shortcut::parse(keystroke).unwrap_or_else(|| panic!("bad keystroke {keystroke:?}"));
        match k.second {
            Some(second) => self
                .chords
                .entry((k.first, second))
                .or_default()
                .push(action),
            None => self.bindings.entry(k.first).or_default().push(action),
        }
    }

    /// Bind a parsed shortcut (once).
    pub fn bind_shortcut(&mut self, k: Shortcut, action: Action) {
        let v = match k.second {
            Some(second) => self.chords.entry((k.first, second)).or_default(),
            None => self.bindings.entry(k.first).or_default(),
        };
        if !v.contains(&action) {
            v.push(action);
        }
    }

    /// Bind a parsed shortcut ahead of what it already runs (a keymap
    /// preset's, D-902: its keys win over the defaults').
    pub fn bind_shortcut_first(&mut self, k: Shortcut, action: Action) {
        let v = match k.second {
            Some(second) => self.chords.entry((k.first, second)).or_default(),
            None => self.bindings.entry(k.first).or_default(),
        };
        v.retain(|a| *a != action);
        v.insert(0, action);
    }

    /// Whether `k` starts a two-stroke shortcut.
    pub fn starts_chord(&self, k: &Keystroke) -> bool {
        self.chords.keys().any(|(first, _)| first == k)
    }

    /// The two-stroke shortcuts starting with `first`: each second stroke
    /// and its actions (for the hint while waiting).
    pub fn chords_after(&self, first: &Keystroke) -> Vec<(Keystroke, Vec<Action>)> {
        let mut v: Vec<(Keystroke, Vec<Action>)> = self
            .chords
            .iter()
            .filter(|((f, _), _)| f == first)
            .map(|((_, second), a)| (second.clone(), a.clone()))
            .collect();
        v.sort_by_key(|(k, _)| k.to_string());
        v
    }

    /// What pressing `k` means, with `pending` the first stroke waiting
    /// (updated). A keystroke that starts a two-stroke shortcut waits for
    /// the second, even when it's bound alone too (IntelliJ's rule); a
    /// second stroke that finishes none is dropped, as is Escape.
    pub fn resolve(&self, pending: &mut Option<Keystroke>, k: &Keystroke) -> Resolved {
        if let Some(first) = pending.take() {
            return match self.chords.get(&(first, k.clone())) {
                Some(a) => Resolved::Actions(a.clone()),
                None => Resolved::Dropped,
            };
        }
        if self.starts_chord(k) {
            *pending = Some(k.clone());
            return Resolved::Waiting;
        }
        Resolved::Actions(self.lookup(k).to_vec())
    }

    /// Bind `action` ahead of what `keystroke` already does (D-651: ⌃M's
    /// Commit Message History in the message box before Move to Matching
    /// Brace, which then runs wherever it doesn't apply).
    pub fn bind_first(&mut self, keystroke: &str, action: Action) {
        let k =
            Keystroke::parse(keystroke).unwrap_or_else(|| panic!("bad keystroke {keystroke:?}"));
        let v = self.bindings.entry(k).or_default();
        v.retain(|a| *a != action);
        v.insert(0, action);
    }

    /// Bind a mouse shortcut (S21).
    pub fn bind_mouse(&mut self, m: MouseShortcut, action: Action) {
        let v = self.mouse.entry(m).or_default();
        if !v.contains(&action) {
            v.push(action);
        }
    }

    /// The actions a mouse shortcut is bound to.
    pub fn lookup_mouse(&self, m: &MouseShortcut) -> &[Action] {
        self.mouse.get(m).map_or(&[], Vec::as_slice)
    }

    /// An action's mouse shortcuts.
    pub fn mouse_shortcuts_for(&self, action: &Action) -> Vec<MouseShortcut> {
        let mut v: Vec<MouseShortcut> = self
            .mouse
            .iter()
            .filter(|(_, a)| a.contains(action))
            .map(|(m, _)| m.clone())
            .collect();
        v.sort_by_key(|m| m.to_string());
        v
    }

    /// Every mouse shortcut taken away (they're bound again from the
    /// settings).
    pub fn clear_mouse(&mut self) {
        self.mouse.clear();
    }

    pub fn lookup(&self, k: &Keystroke) -> &[Action] {
        self.bindings.get(k).map_or(&[], Vec::as_slice)
    }

    /// Bind a parsed keystroke.
    pub fn bind_keystroke(&mut self, k: Keystroke, action: Action) {
        let v = self.bindings.entry(k).or_default();
        if !v.contains(&action) {
            v.push(action);
        }
    }

    /// Remove every binding of `action` (before rebinding it: a keymap
    /// override, D-162).
    pub fn unbind_action(&mut self, action: &Action) {
        for v in self.bindings.values_mut() {
            v.retain(|a| a != action);
        }
        self.bindings.retain(|_, v| !v.is_empty());
        for v in self.chords.values_mut() {
            v.retain(|a| a != action);
        }
        self.chords.retain(|_, v| !v.is_empty());
    }

    /// Every shortcut bound to `action`: its keystrokes, then its
    /// two-stroke shortcuts (for Find Action and the Keymap page).
    pub fn shortcuts_for(&self, action: &Action) -> Vec<Shortcut> {
        let mut v: Vec<Shortcut> = self
            .keystrokes_for(action)
            .into_iter()
            .map(Shortcut::from)
            .collect();
        let mut chords: Vec<Shortcut> = self
            .chords
            .iter()
            .filter(|(_, a)| a.contains(action))
            .map(|((f, s), _)| Shortcut {
                first: f.clone(),
                second: Some(s.clone()),
            })
            .collect();
        chords.sort_by_key(|k| k.to_string());
        v.extend(chords);
        v
    }

    /// Actions bound to `k`.
    pub fn actions_for(&self, k: &Keystroke) -> Vec<Action> {
        self.bindings.get(k).cloned().unwrap_or_default()
    }

    /// Keystrokes bound to `action` (for menus and Find Action).
    pub fn keystrokes_for(&self, action: &Action) -> Vec<Keystroke> {
        let mut v: Vec<Keystroke> = self
            .bindings
            .iter()
            .filter(|(_, a)| a.contains(action))
            .map(|(k, _)| k.clone())
            .collect();
        v.sort_by_key(|k| k.to_string());
        v
    }

    /// The default macOS keymap, mirroring IntelliJ's "macOS" keymap for the
    /// commands implemented so far. IntelliJ action IDs in comments.
    pub fn default_macos() -> Self {
        use actions::*;
        let mut m = Self::default();
        for (keys, action) in [
            // Caret movement (EditorUp, EditorDown, EditorLeft, EditorRight)
            ("up", MOVE_UP),
            ("down", MOVE_DOWN),
            ("left", MOVE_LEFT),
            ("right", MOVE_RIGHT),
            ("alt+left", MOVE_WORD_LEFT),   // EditorPreviousWord
            ("alt+right", MOVE_WORD_RIGHT), // EditorNextWord
            ("cmd+left", MOVE_TO_BEGINNING_OF_LINE), // EditorLineStart
            ("home", MOVE_TO_BEGINNING_OF_LINE),
            ("cmd+right", MOVE_TO_END_OF_LINE), // EditorLineEnd
            ("end", MOVE_TO_END_OF_LINE),
            ("cmd+up", MOVE_TO_BEGINNING_OF_DOCUMENT), // EditorTextStart
            ("cmd+down", MOVE_TO_END_OF_DOCUMENT),     // EditorTextEnd
            ("pageup", PAGE_UP),                       // EditorPageUp
            ("pagedown", PAGE_DOWN),                   // EditorPageDown
            // …with selection (EditorUpWithSelection, …)
            ("shift+up", MOVE_UP_SEL),
            ("shift+down", MOVE_DOWN_SEL),
            ("shift+left", MOVE_LEFT_SEL),
            ("shift+right", MOVE_RIGHT_SEL),
            ("alt+shift+left", MOVE_WORD_LEFT_SEL),
            ("alt+shift+right", MOVE_WORD_RIGHT_SEL),
            ("cmd+shift+left", MOVE_TO_BEGINNING_OF_LINE_SEL),
            ("shift+home", MOVE_TO_BEGINNING_OF_LINE_SEL),
            ("cmd+shift+right", MOVE_TO_END_OF_LINE_SEL),
            ("shift+end", MOVE_TO_END_OF_LINE_SEL),
            // ⇧⌘↑/↓ are Move Statement's (D-251); IntelliJ's macOS keys
            // for these are ⇧⌘Home/End.
            ("cmd+shift+home", MOVE_TO_BEGINNING_OF_DOCUMENT_SEL),
            ("cmd+shift+end", MOVE_TO_END_OF_DOCUMENT_SEL),
            ("shift+pageup", PAGE_UP_SEL),
            // S19: IntelliJ macOS's.
            ("cmd+pageup", CARET_TO_PAGE_TOP),
            ("cmd+pagedown", CARET_TO_PAGE_BOTTOM),
            ("shift+cmd+pageup", CARET_TO_PAGE_TOP_SEL),
            ("shift+cmd+pagedown", CARET_TO_PAGE_BOTTOM_SEL),
            ("ctrl+l", SCROLL_TO_CENTER),
            // IntelliJ's double-modifier gestures (S19: in the keymap,
            // so they can be removed or given to another action).
            ("double-shift", SEARCH_EVERYWHERE),
            ("double-ctrl", RUN_ANYTHING),
            ("cmd+q", QUIT),
            ("ctrl+alt+i", AUTO_INDENT_LINES),
            ("cmd+alt+=", EXPAND_RECURSIVELY),
            ("cmd+alt+-", COLLAPSE_RECURSIVELY),
            ("shift+pagedown", PAGE_DOWN_SEL),
            // Editing (EditorBackSpace, EditorDelete, EditorDeleteToWordStart,
            // EditorEnter, EditorTab, EditorUnindentSelection, EditorEscape)
            ("backspace", DELETE_BACKWARD),
            ("shift+backspace", DELETE_BACKWARD),
            ("delete", DELETE_FORWARD),
            ("alt+backspace", DELETE_WORD_BACKWARD),
            ("alt+delete", DELETE_WORD_FORWARD),
            // A live template's abbreviation first (D-643).
            ("enter", EXPAND_LIVE_TEMPLATE_ENTER),
            ("enter", INSERT_NEWLINE),
            // An editor starts a new line (D-587); elsewhere, a newline.
            ("shift+enter", START_NEW_LINE),
            ("shift+enter", INSERT_NEWLINE),
            ("cmd+alt+enter", START_NEW_LINE_BEFORE),
            ("cmd+shift+enter", COMPLETE_STATEMENT),
            ("ctrl+m", MATCH_BRACE),
            ("cmd+alt+[", CODE_BLOCK_START),
            ("cmd+alt+]", CODE_BLOCK_END),
            ("cmd+alt+shift+left", MOVE_ELEMENT_LEFT),
            ("cmd+alt+shift+right", MOVE_ELEMENT_RIGHT),
            ("cmd+alt+shift+v", PASTE_PLAIN),
            ("cmd+shift+v", PASTE_FROM_HISTORY),
            ("ctrl+alt+shift+down", NEXT_CHANGE),
            ("alt+shift+6, f", FOCUS_GUTTER),
            ("ctrl+alt+shift+up", PREVIOUS_CHANGE),
            ("ctrl+down", METHOD_DOWN),
            ("ctrl+up", METHOD_UP),
            ("cmd+shift+t", REOPEN_CLOSED_TAB),
            ("cmd+shift+e", RECENT_LOCATIONS),
            ("alt+shift+.", INCREASE_FONT_SIZE),
            ("ctrl+alt+o", OPTIMIZE_IMPORTS),
            ("ctrl+shift+p", TYPE_INFO),
            ("alt+space", QUICK_DEFINITION),
            ("ctrl+alt+h", CALL_HIERARCHY),
            ("cmd+f1", ERROR_DESCRIPTION),
            ("cmd+alt+shift+l", REFORMAT_FILE),
            ("cmd+alt+shift+i", RUN_INSPECTION),
            ("cmd+.", COLLAPSE_SELECTION),
            ("cmd+alt+.", GOTO_CUSTOM_REGION),
            ("alt+shift+,", DECREASE_FONT_SIZE),
            // A live template's abbreviation first (D-627).
            ("tab", EXPAND_LIVE_TEMPLATE),
            ("tab", INSERT_TAB),
            ("shift+tab", INSERT_BACKTAB),
            ("escape", CANCEL),
            // Clipboard, undo ($SelectAll, $Copy, $Cut, $Paste, $Undo, $Redo)
            ("cmd+a", SELECT_ALL),
            ("cmd+c", COPY),
            ("cmd+x", CUT),
            ("cmd+v", PASTE),
            ("cmd+z", UNDO),
            ("cmd+shift+z", REDO),
            // IDE (SaveAll, EditorDuplicate, EditorDeleteLine, ExpandAll,
            // CollapseAll)
            ("cmd+s", SAVE_ALL),
            ("cmd+d", DUPLICATE_LINE),
            // SelectNextOccurrence, UnselectPreviousOccurrence,
            // SelectAllOccurrences, EditorAddCaretPerSelectedLine. Clone
            // Caret Above/Below have no keys on macOS (IntelliJ's is a
            // double-⌥ gesture).
            ("ctrl+g", ADD_NEXT_OCCURRENCE),
            ("ctrl+shift+g", UNSELECT_OCCURRENCE),
            ("ctrl+cmd+g", SELECT_ALL_OCCURRENCES),
            ("alt+shift+g", CARETS_TO_LINE_ENDS),
            ("cmd+shift+8", COLUMN_MODE), // EditorToggleColumnMode
            ("ctrl+alt+q", TOGGLE_RENDERED_DOC), // ToggleRenderedDocPresentation
            ("cmd+backspace", DELETE_LINE),
            // Editing essentials (D-251).
            ("cmd+/", COMMENT_LINE),
            ("alt+cmd+/", COMMENT_BLOCK),
            ("alt+shift+up", MOVE_LINE_UP),
            ("alt+shift+down", MOVE_LINE_DOWN),
            ("cmd+shift+up", MOVE_STATEMENT_UP),
            ("cmd+shift+down", MOVE_STATEMENT_DOWN),
            ("ctrl+shift+j", JOIN_LINES),
            ("cmd+shift+u", TOGGLE_CASE),
            ("alt+up", EXTEND_SELECTION),
            ("alt+down", SHRINK_SELECTION),
            ("cmd+e", RECENT_FILES),
            ("f3", TOGGLE_BOOKMARK),
            ("cmd+f3", SHOW_BOOKMARKS),
            // The editor's folding first; in a tree they aren't handled,
            // so the tree's Expand All / Collapse All take the keys.
            ("cmd+=", EXPAND_REGION),
            ("cmd+-", COLLAPSE_REGION),
            ("cmd+shift+=", EXPAND_ALL_REGIONS),
            ("cmd+shift+-", COLLAPSE_ALL_REGIONS),
            ("cmd+=", EXPAND_ALL),
            ("cmd+-", COLLAPSE_ALL),
            // OxIDE debugging (not in IntelliJ; Cmd+Shift+F is Find in Path).
            ("cmd+shift+a", FIND_ACTION),           // GotoAction
            ("cmd+shift+o", GOTO_FILE),             // GotoFile
            ("cmd+o", GOTO_CLASS),                  // GotoClass
            ("cmd+alt+o", GOTO_SYMBOL),             // GotoSymbol
            ("cmd+f12", FILE_STRUCTURE),            // FileStructurePopup
            ("cmd+b", GOTO_DECLARATION),            // GotoDeclaration
            ("cmd+alt+b", GOTO_IMPLEMENTATION),     // GotoImplementation
            ("cmd+shift+b", GOTO_TYPE_DECLARATION), // GotoTypeDeclaration
            ("cmd+u", GOTO_SUPER_METHOD),           // GotoSuperMethod
            // Before the debugger's Set Value, which F2 is in its
            // Variables (D-584): an editor takes it first.
            ("f2", NEXT_ERROR),                          // GotoNextError
            ("shift+f2", PREVIOUS_ERROR),                // GotoPreviousError
            ("cmd+[", NAVIGATE_BACK),                    // Back
            ("cmd+]", NAVIGATE_FORWARD),                 // Forward
            ("cmd+shift+backspace", LAST_EDIT_LOCATION), // JumpToLastChange
            ("ctrl+space", CODE_COMPLETION),             // CodeCompletion
            ("f1", QUICK_DOCUMENTATION),                 // QuickJavaDoc
            ("cmd+p", PARAMETER_INFO),                   // ParameterInfo
            ("alt+enter", SHOW_INTENTION_ACTIONS),       // ShowIntentionActions
            ("cmd+alt+t", SURROUND_WITH),                // SurroundWith
            ("cmd+j", INSERT_LIVE_TEMPLATE),             // InsertLiveTemplate
            ("cmd+alt+j", SURROUND_WITH_LIVE_TEMPLATE),  // SurroundWithLiveTemplate
            ("cmd+shift+delete", UNWRAP),                // Unwrap
            ("shift+f6", RENAME),                        // RenameElement
            ("ctrl+t", REFACTOR_THIS),                   // Refactorings.QuickListPopupAction
            ("cmd+n", GENERATE),                         // Generate
            ("cmd+alt+v", EXTRACT_VARIABLE),             // IntroduceVariable
            ("cmd+alt+c", EXTRACT_CONSTANT),             // IntroduceConstant
            ("cmd+alt+p", INTRODUCE_PARAMETER),          // IntroduceParameter
            ("cmd+alt+m", EXTRACT_METHOD),               // ExtractMethod
            ("cmd+alt+n", INLINE),                       // Inline
            ("cmd+f6", CHANGE_SIGNATURE),                // ChangeSignature
            ("f6", MOVE),                                // Move
            ("alt+tab", NEXT_SPLITTER),                  // NextSplitter
            ("cmd+f", FIND),                             // Find
            ("cmd+r", REPLACE),                          // Replace
            // F3 is Toggle Bookmark on macOS (D-251).
            ("cmd+g", FIND_NEXT),              // FindNext
            ("cmd+shift+g", FIND_PREVIOUS),    // FindPrevious
            ("cmd+shift+f", FIND_IN_FILES),    // FindInPath
            ("cmd+shift+r", REPLACE_IN_FILES), // ReplaceInPath
            ("cmd+alt+l", REFORMAT_CODE),      // ReformatCode
            ("alt+cmd+f7", SHOW_USAGES),       // ShowUsages
            ("alt+f7", FIND_USAGES),           // FindUsages
            ("cmd+1", PROJECT_TOOL_WINDOW),    // ActivateProjectToolWindow
            ("cmd+alt+shift+f", FLASH_REPAINTS),
            ("alt+f3", TOGGLE_BOOKMARK_MNEMONIC), // ToggleBookmarkWithMnemonic
        ] {
            m.bind(keys, action);
        }
        // GotoBookmark0-9 and ToggleBookmark0-9 (D-905).
        for n in 0..10 {
            m.bind(&format!("ctrl+{n}"), GOTO_BOOKMARK[n].clone());
            m.bind(
                &format!("ctrl+shift+{n}"),
                TOGGLE_NUMBERED_BOOKMARK[n].clone(),
            );
        }
        m
    }
}

/// What an action is called in the UI (Find Action, menus).
#[derive(Clone, Debug)]
pub struct ActionInfo {
    pub action: Action,
    pub title: Cow<'static, str>,
}

/// Known actions and their titles, in IntelliJ's wording where it has one.
#[derive(Clone, Debug, Default)]
pub struct ActionRegistry {
    pub entries: Vec<ActionInfo>,
}

impl ActionRegistry {
    pub fn register(&mut self, action: Action, title: &'static str) {
        let title = match crate::i18n::tr(title) {
            Cow::Borrowed(_) => Cow::Borrowed(title),
            Cow::Owned(t) => Cow::Owned(t),
        };
        self.entries.push(ActionInfo { action, title });
    }

    /// Register with a title made at runtime (e.g. a contributed tool
    /// window's name).
    pub fn register_owned(&mut self, action: Action, title: String) {
        self.entries.push(ActionInfo {
            action,
            title: Cow::Owned(crate::i18n::tr_owned(title)),
        });
    }

    pub fn title(&self, action: &Action) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.action == *action)
            .map(|e| e.title.as_ref())
    }

    /// The standard actions.
    pub fn standard() -> Self {
        use actions::*;
        let mut r = Self::default();
        for (a, t) in [
            (MOVE_UP, "Move Caret Up"),
            (MOVE_DOWN, "Move Caret Down"),
            (MOVE_LEFT, "Move Caret Left"),
            (MOVE_RIGHT, "Move Caret Right"),
            (MOVE_WORD_LEFT, "Move Caret to Previous Word"),
            (MOVE_WORD_RIGHT, "Move Caret to Next Word"),
            (MOVE_TO_BEGINNING_OF_LINE, "Move Caret to Line Start"),
            (MOVE_TO_END_OF_LINE, "Move Caret to Line End"),
            (MOVE_TO_BEGINNING_OF_DOCUMENT, "Move Caret to Text Start"),
            (MOVE_TO_END_OF_DOCUMENT, "Move Caret to Text End"),
            (PAGE_UP, "Move Page Up"),
            (PAGE_DOWN, "Move Page Down"),
            (
                MOVE_WORD_LEFT_SEL,
                "Move Caret to Previous Word with Selection",
            ),
            (
                MOVE_WORD_RIGHT_SEL,
                "Move Caret to Next Word with Selection",
            ),
            (
                MOVE_TO_BEGINNING_OF_LINE_SEL,
                "Move Caret to Line Start with Selection",
            ),
            (
                MOVE_TO_END_OF_LINE_SEL,
                "Move Caret to Line End with Selection",
            ),
            (DELETE_WORD_BACKWARD, "Delete to Word Start"),
            (DELETE_WORD_FORWARD, "Delete to Word End"),
            (
                MOVE_WORD_LEFT_HUMPS,
                "Move Caret to Previous Word in Different \"CamelHumps\" Mode",
            ),
            (
                MOVE_WORD_RIGHT_HUMPS,
                "Move Caret to Next Word in Different \"CamelHumps\" Mode",
            ),
            (
                MOVE_WORD_LEFT_HUMPS_SEL,
                "Move Caret to Previous Word with Selection in Different \"CamelHumps\" Mode",
            ),
            (
                MOVE_WORD_RIGHT_HUMPS_SEL,
                "Move Caret to Next Word with Selection in Different \"CamelHumps\" Mode",
            ),
            (
                DELETE_WORD_BACKWARD_HUMPS,
                "Delete to Word Start in Different \"CamelHumps\" Mode",
            ),
            (
                DELETE_WORD_FORWARD_HUMPS,
                "Delete to Word End in Different \"CamelHumps\" Mode",
            ),
            (DELETE_LINE, "Delete Line"),
            (DUPLICATE_LINE, "Duplicate Line or Selection"),
            (COMMENT_LINE, "Comment with Line Comment"),
            (COMMENT_BLOCK, "Comment with Block Comment"),
            (MOVE_LINE_UP, "Move Line Up"),
            (MOVE_LINE_DOWN, "Move Line Down"),
            (MOVE_STATEMENT_UP, "Move Statement Up"),
            (MOVE_STATEMENT_DOWN, "Move Statement Down"),
            (JOIN_LINES, "Join Lines"),
            (FILL_PARAGRAPH, "Fill Paragraph"),
            (TOGGLE_CASE, "Toggle Case"),
            (EXTEND_SELECTION, "Extend Selection"),
            (SHRINK_SELECTION, "Shrink Selection"),
            (RECENT_FILES, "Recent Files"),
            (TOGGLE_BOOKMARK, "Toggle Bookmark"),
            (SHOW_BOOKMARKS, "Show All Bookmarks"),
            (ADD_NEXT_OCCURRENCE, "Add Selection for Next Occurrence"),
            (UNSELECT_OCCURRENCE, "Unselect Occurrence"),
            (SELECT_ALL_OCCURRENCES, "Select All Occurrences"),
            (CARETS_TO_LINE_ENDS, "Add Carets to Ends of Selected Lines"),
            (CLONE_CARET_ABOVE, "Clone Caret Above"),
            (CLONE_CARET_BELOW, "Clone Caret Below"),
            (COLUMN_MODE, "Column Selection Mode"),
            (TOGGLE_SOFT_WRAP, "Soft-Wrap"),
            (EXPAND_REGION, "Expand"),
            (COLLAPSE_REGION, "Collapse"),
            (EXPAND_ALL_REGIONS, "Expand All"),
            (COLLAPSE_ALL_REGIONS, "Collapse All"),
            (TOGGLE_RENDERED_DOC, "Toggle Rendered View"),
            (TOGGLE_ALL_RENDERED_DOCS, "Render All Doc Comments"),
            (SELECT_ALL, "Select All"),
            (COPY, "Copy"),
            (CUT, "Cut"),
            (PASTE, "Paste"),
            (UNDO, "Undo"),
            (REDO, "Redo"),
            (SAVE_ALL, "Save All"),
            (EXPAND_ALL, "Expand All"),
            (COLLAPSE_ALL, "Collapse All"),
            (FIND_ACTION, "Find Action…"),
            (SEARCH_EVERYWHERE, "Search Everywhere"),
            (RUN_ANYTHING, "Run Anything"),
            (GOTO_FILE, "File…"),
            (GOTO_CLASS, "Class…"),
            (GOTO_SYMBOL, "Symbol…"),
            (FILE_STRUCTURE, "File Structure"),
            (GOTO_DECLARATION, "Declaration or Usages"),
            (GOTO_IMPLEMENTATION, "Implementation(s)"),
            (GOTO_TYPE_DECLARATION, "Type Declaration"),
            (GOTO_SUPER_METHOD, "Super Method"),
            (NEXT_ERROR, "Next Highlighted Error"),
            (PREVIOUS_ERROR, "Previous Highlighted Error"),
            (NAVIGATE_BACK, "Back"),
            (NAVIGATE_FORWARD, "Forward"),
            (LAST_EDIT_LOCATION, "Last Edit Location"),
            (NEXT_EDIT_LOCATION, "Next Edit Location"),
            (CODE_COMPLETION, "Basic Completion"),
            (QUICK_DOCUMENTATION, "Quick Documentation"),
            (PARAMETER_INFO, "Parameter Info"),
            (SHOW_INTENTION_ACTIONS, "Show Context Actions"),
            (SURROUND_WITH, "Surround With…"),
            (EXPAND_LIVE_TEMPLATE, "Expand Live Template by Tab"),
            (EXPAND_LIVE_TEMPLATE_ENTER, "Expand Live Template by Enter"),
            (INSERT_LIVE_TEMPLATE, "Insert Live Template…"),
            (SURROUND_WITH_LIVE_TEMPLATE, "Surround with Live Template…"),
            (SAVE_AS_LIVE_TEMPLATE, "Save as Live Template…"),
            (UNWRAP, "Unwrap/Remove…"),
            (RENAME, "Rename…"),
            (REFACTOR_THIS, "Refactor This…"),
            (GENERATE, "Generate…"),
            (EXTRACT_VARIABLE, "Introduce Variable…"),
            (EXTRACT_CONSTANT, "Introduce Constant…"),
            (INTRODUCE_PARAMETER, "Introduce Parameter…"),
            (EXTRACT_METHOD, "Extract Method…"),
            (INLINE, "Inline…"),
            (CHANGE_SIGNATURE, "Change Signature…"),
            (MOVE, "Move…"),
            (SHOW_USAGES, "Show Usages"),
            (FIND, "Find…"),
            (REPLACE, "Replace…"),
            (FIND_NEXT, "Find Next Occurrence"),
            (FIND_PREVIOUS, "Find Previous Occurrence"),
            (FIND_IN_FILES, "Find in Files…"),
            (REPLACE_IN_FILES, "Replace in Files…"),
            (REFORMAT_CODE, "Reformat Code"),
            (SHOW_BACKGROUND_TASKS, "Show Background Tasks"),
            (SHOW_LANGUAGE_SERVICES, "Show Language Services"),
            (RESTART_LANGUAGE_SERVERS, "Restart Language Servers"),
            (SPLIT_RIGHT, "Split Right"),
            (WINDOW_ZOOM, "Zoom"),
            (SPLIT_DOWN, "Split Down"),
            (UNSPLIT, "Unsplit"),
            (NEXT_SPLITTER, "Goto Next Splitter"),
            (FIND_USAGES, "Find Usages"),
            (PROJECT_TOOL_WINDOW, "Project"),
            (START_NEW_LINE, "Start New Line"),
            (START_NEW_LINE_BEFORE, "Start New Line Before Current"),
            (COMPLETE_STATEMENT, "Complete Current Statement"),
            (MATCH_BRACE, "Move Caret to Matching Brace"),
            (CODE_BLOCK_START, "Move Caret to Code Block Start"),
            (CODE_BLOCK_END, "Move Caret to Code Block End"),
            (MOVE_ELEMENT_LEFT, "Move Element Left"),
            (MOVE_ELEMENT_RIGHT, "Move Element Right"),
            (PASTE_PLAIN, "Paste as Plain Text"),
            (TRANSPOSE, "Transpose"),
            (QUIT, "Quit OxIDE"),
            (SORT_LINES, "Sort Lines"),
            (REVERSE_LINES, "Reverse Lines"),
            (AUTO_INDENT_LINES, "Auto-Indent Lines"),
            (FIND_WORD_AT_CARET, "Next Occurrence of the Word at Caret"),
            (SCROLL_TO_CENTER, "Scroll to Center"),
            (CARET_TO_PAGE_TOP, "Move Caret to Page Top"),
            (CARET_TO_PAGE_BOTTOM, "Move Caret to Page Bottom"),
            (
                CARET_TO_PAGE_TOP_SEL,
                "Move Caret to Page Top with Selection",
            ),
            (
                CARET_TO_PAGE_BOTTOM_SEL,
                "Move Caret to Page Bottom with Selection",
            ),
            (NEXT_PARAGRAPH, "Move Caret to Next Paragraph"),
            (PREVIOUS_PARAGRAPH, "Move Caret to Previous Paragraph"),
            (
                NEXT_PARAGRAPH_SEL,
                "Move Caret to Next Paragraph with Selection",
            ),
            (
                PREVIOUS_PARAGRAPH_SEL,
                "Move Caret to Previous Paragraph with Selection",
            ),
            (EXPAND_RECURSIVELY, "Expand Recursively"),
            (COLLAPSE_RECURSIVELY, "Collapse Recursively"),
            (EXPAND_DOC_COMMENTS, "Expand Doc Comments"),
            (COLLAPSE_DOC_COMMENTS, "Collapse Doc Comments"),
            (EXPAND_TO_LEVEL[0].clone(), "Expand to Level 1"),
            (EXPAND_TO_LEVEL[1].clone(), "Expand to Level 2"),
            (EXPAND_TO_LEVEL[2].clone(), "Expand to Level 3"),
            (EXPAND_TO_LEVEL[3].clone(), "Expand to Level 4"),
            (EXPAND_TO_LEVEL[4].clone(), "Expand to Level 5"),
            (EXPAND_ALL_TO_LEVEL[0].clone(), "Expand All to Level 1"),
            (EXPAND_ALL_TO_LEVEL[1].clone(), "Expand All to Level 2"),
            (EXPAND_ALL_TO_LEVEL[2].clone(), "Expand All to Level 3"),
            (EXPAND_ALL_TO_LEVEL[3].clone(), "Expand All to Level 4"),
            (EXPAND_ALL_TO_LEVEL[4].clone(), "Expand All to Level 5"),
            (PASTE_FROM_HISTORY, "Paste from History…"),
            (NEXT_CHANGE, "Next Change"),
            (FOCUS_GUTTER, "Focus Gutter"),
            (PREVIOUS_CHANGE, "Previous Change"),
            (METHOD_DOWN, "Next Method"),
            (METHOD_UP, "Previous Method"),
            (REOPEN_CLOSED_TAB, "Reopen Closed Tab"),
            (PIN_TAB, "Pin Tab"),
            (RECENT_LOCATIONS, "Recent Locations"),
            (INCREASE_FONT_SIZE, "Increase Font Size"),
            (OPTIMIZE_IMPORTS, "Optimize Imports"),
            (TYPE_INFO, "Type Info"),
            (QUICK_DEFINITION, "Quick Definition"),
            (CALL_HIERARCHY, "Call Hierarchy"),
            (ERROR_DESCRIPTION, "Error Description"),
            (REFORMAT_FILE, "Reformat File…"),
            (INSPECT_CODE, "Inspect Code…"),
            (VIEW_OFFLINE_INSPECTIONS, "View Offline Inspection Results…"),
            (CODE_CLEANUP, "Code Cleanup…"),
            (SILENT_CLEANUP, "Silent Code Cleanup"),
            (RUN_INSPECTION, "Run Inspection by Name…"),
            (ZOOM_IDE_IN, "Zoom In IDE"),
            (ZOOM_IDE_OUT, "Zoom Out IDE"),
            (ZOOM_IDE_RESET, "Reset IDE Zoom"),
            (COLLAPSE_SELECTION, "Fold Selection"),
            (GOTO_CUSTOM_REGION, "Custom Folding…"),
            (DECREASE_FONT_SIZE, "Decrease Font Size"),
            (RESET_FONT_SIZE, "Reset Font Size"),
            (FLASH_REPAINTS, "Flash Repainted Regions (Debug)"),
            (TOGGLE_BOOKMARK_MNEMONIC, "Toggle Bookmark with Mnemonic"),
            (EDIT_BOOKMARK, "Edit Bookmark Description…"),
            (NEXT_BOOKMARK, "Next Bookmark"),
            (PREVIOUS_BOOKMARK, "Previous Bookmark"),
            (BOOKMARK_OPEN_TABS, "Bookmark Open Tabs"),
        ] {
            r.register(a, t);
        }
        for n in 0..10 {
            r.register_owned(GOTO_BOOKMARK[n].clone(), format!("Go to Bookmark {n}"));
            r.register_owned(
                TOGGLE_NUMBERED_BOOKMARK[n].clone(),
                format!("Toggle Bookmark {n}"),
            );
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Double-modifier gestures (S19) are keymap entries: shown as
    /// IntelliJ shows them, and looked up as any keystroke.
    #[test]
    fn double_modifiers_are_in_the_keymap() {
        let k = Keystroke::parse("double-shift").unwrap();
        assert_eq!(k.display_mac(), "⇧⇧");
        let m = Keymap::default_macos();
        assert_eq!(m.lookup(&k), [actions::SEARCH_EVERYWHERE]);
        assert_eq!(
            m.lookup(&Keystroke::parse("double-ctrl").unwrap()),
            [actions::RUN_ANYTHING]
        );
    }

    /// Two-stroke shortcuts (D-901): parsed and shown as IntelliJ writes
    /// them; the first stroke waits (even when bound alone too), the
    /// second runs the shortcut's actions, and one that finishes nothing
    /// (or Escape) is dropped.
    /// Mouse shortcuts (S21): written and read, from a press, bound.
    #[test]
    fn mouse_shortcuts_parse_and_bind() {
        use winit::event::MouseButton;
        let m = MouseShortcut::parse("alt+shift+click").unwrap();
        assert_eq!(m.to_string(), "alt+shift+click");
        assert_eq!(m.display_mac(), "⌥⇧Click");
        assert!(
            MouseShortcut::parse("click").is_none(),
            "a plain click is the mouse's"
        );
        assert!(MouseShortcut::parse("middle-click").is_some());
        assert!(MouseShortcut::parse("cmd+wheel").is_none());
        let pressed = MouseShortcut::from_press(
            MouseButton::Left,
            ModifiersState::ALT | ModifiersState::SHIFT,
            1,
        );
        assert_eq!(pressed.as_ref(), Some(&m));
        assert!(MouseShortcut::from_press(MouseButton::Left, ModifiersState::empty(), 1).is_none());
        assert_eq!(
            MouseShortcut::from_press(MouseButton::Back, ModifiersState::empty(), 1)
                .unwrap()
                .to_string(),
            "back"
        );
        let mut k = Keymap::default();
        let a = Action::new("editor.gotoDeclaration");
        k.bind_mouse(m.clone(), a.clone());
        assert_eq!(k.lookup_mouse(&m), std::slice::from_ref(&a));
        assert_eq!(k.mouse_shortcuts_for(&a), [m]);
        k.clear_mouse();
        assert!(k.mouse_shortcuts_for(&a).is_empty());
    }

    #[test]
    fn two_stroke_shortcuts_wait_for_their_second_stroke() {
        let k = Shortcut::parse("cmd+k, cmd+c").unwrap();
        assert_eq!(k.to_string(), "cmd+k, cmd+c");
        assert_eq!(k.display_mac(), "⌘K, ⌘C");
        assert_eq!(Shortcut::parse("cmd+k").unwrap().second, None);
        assert_eq!(Shortcut::parse("cmd+k, c, d"), None);
        // A comma as the key.
        assert_eq!(Shortcut::parse("alt+shift+,").unwrap().first.key, ",");
        let k = Shortcut::parse("cmd+k, cmd+,").unwrap();
        assert_eq!(k.second.unwrap().key, ",");
        let (comment, commit, find) = (
            Action::new("comment"),
            Action::new("commit"),
            Action::new("find"),
        );
        let mut m = Keymap::default();
        m.bind("cmd+k, cmd+c", comment.clone());
        m.bind("cmd+k", commit.clone());
        m.bind("cmd+f", find.clone());
        let ks = |s: &str| Keystroke::parse(s).unwrap();
        let mut pending = None;
        assert_eq!(m.resolve(&mut pending, &ks("cmd+k")), Resolved::Waiting);
        assert_eq!(pending, Some(ks("cmd+k")));
        assert_eq!(
            m.resolve(&mut pending, &ks("cmd+c")),
            Resolved::Actions(vec![comment.clone()])
        );
        assert_eq!(pending, None);
        // Not a second stroke of anything: dropped, then keys as usual.
        m.resolve(&mut pending, &ks("cmd+k"));
        assert_eq!(m.resolve(&mut pending, &ks("escape")), Resolved::Dropped);
        assert_eq!(
            m.resolve(&mut pending, &ks("cmd+f")),
            Resolved::Actions(vec![find.clone()])
        );
        assert_eq!(
            m.resolve(&mut pending, &ks("cmd+j")),
            Resolved::Actions(Vec::new())
        );
        // Listed for the action, after its one-stroke shortcuts.
        m.bind("ctrl+slash", comment.clone());
        assert_eq!(
            m.shortcuts_for(&comment),
            [
                Shortcut::parse("ctrl+slash").unwrap(),
                Shortcut::parse("cmd+k, cmd+c").unwrap()
            ]
        );
        assert_eq!(
            m.chords_after(&ks("cmd+k")),
            [(ks("cmd+c"), vec![comment.clone()])]
        );
        // Not a menu's key equivalent: the window must see it to wait.
        assert_eq!(crate::kit::menu::menu_keystroke(&m, &commit), None);
        m.unbind_action(&comment);
        assert!(!m.starts_chord(&ks("cmd+k")));
        assert_eq!(
            crate::kit::menu::menu_keystroke(&m, &commit),
            Some(ks("cmd+k"))
        );
    }

    #[test]
    fn parses_and_prints_keystrokes() {
        let k = Keystroke::parse("cmd+Shift+Z").unwrap();
        assert!(k.cmd && k.shift && !k.alt && !k.ctrl);
        assert_eq!(k.key, "z");
        assert_eq!(k.to_string(), "shift+cmd+z");
        assert_eq!(Keystroke::parse("alt+left").unwrap().key, "left");
        assert!(Keystroke::parse("hyper+x").is_none());
        assert!(Keystroke::parse("").is_none());
        assert_eq!(Keystroke::parse("cmd+minus").unwrap().key, "-");
    }

    #[test]
    fn keystroke_from_winit_key_and_modifiers() {
        let shift_cmd = ModifiersState::SHIFT | ModifiersState::SUPER;
        let k = Keystroke::from_key(&Key::Character("z".into()), shift_cmd).unwrap();
        assert_eq!(k, Keystroke::parse("cmd+shift+z").unwrap());
        let k =
            Keystroke::from_key(&Key::Named(NamedKey::ArrowDown), ModifiersState::empty()).unwrap();
        assert_eq!(k.key, "down");
        assert!(!k.is_text());
        assert!(Keystroke::parse("a").unwrap().is_text());
        assert!(!Keystroke::parse("cmd+a").unwrap().is_text());
    }

    /// Every function key the default keymap binds can come from the
    /// keyboard: F7 and up were once missing, so ⌥F7 and ⌥⌘F7 worked only
    /// from the menu.
    #[test]
    fn every_bound_function_key_is_reachable() {
        let keys = [
            NamedKey::F1,
            NamedKey::F2,
            NamedKey::F3,
            NamedKey::F4,
            NamedKey::F5,
            NamedKey::F6,
            NamedKey::F7,
            NamedKey::F8,
            NamedKey::F9,
            NamedKey::F10,
            NamedKey::F11,
            NamedKey::F12,
        ];
        let km = Keymap::default_macos();
        let mut bound = 0;
        for k in km.bindings.keys() {
            let Some(n) = k
                .key
                .strip_prefix('f')
                .and_then(|n| n.parse::<usize>().ok())
            else {
                continue;
            };
            let mut mods = ModifiersState::empty();
            mods.set(ModifiersState::SUPER, k.cmd);
            mods.set(ModifiersState::CONTROL, k.ctrl);
            mods.set(ModifiersState::ALT, k.alt);
            mods.set(ModifiersState::SHIFT, k.shift);
            let from_key = Keystroke::from_key(&Key::Named(keys[n - 1]), mods);
            assert_eq!(from_key.as_ref(), Some(k), "{k:?}");
            bound += 1;
        }
        assert!(bound >= 4, "F1, ⇧F6, ⌥F7, ⌥⌘F7 at least");
    }

    #[test]
    fn mac_notation() {
        let show = |s: &str| Keystroke::parse(s).unwrap().display_mac();
        assert_eq!(show("cmd+d"), "⌘D");
        assert_eq!(show("alt+shift+left"), "⌥⇧←");
        assert_eq!(show("cmd+backspace"), "⌘⌫");
        assert_eq!(show("cmd+shift+a"), "⇧⌘A");
    }

    #[test]
    fn default_keymap_matches_intellij_macos_for_core_commands() {
        let m = Keymap::default_macos();
        let get = |s: &str| m.lookup(&Keystroke::parse(s).unwrap()).to_vec();
        assert_eq!(get("cmd+shift+z"), vec![actions::REDO]);
        assert_eq!(get("cmd+d"), vec![actions::DUPLICATE_LINE]);
        assert_eq!(get("alt+left"), vec![actions::MOVE_WORD_LEFT]);
        assert_eq!(get("escape"), vec![actions::CANCEL]);
        assert!(
            get("a").is_empty(),
            "printable characters are never commands"
        );
        assert_eq!(get("cmd+shift+f"), vec![actions::FIND_IN_FILES]);
        // D-587: ⇧⏎ starts a new line where an editor takes it, else is a
        // newline; ⌥⌘[ and ⌥⌘] parse to their brackets.
        assert_eq!(
            get("shift+enter"),
            vec![actions::START_NEW_LINE, actions::INSERT_NEWLINE]
        );
        assert_eq!(get("cmd+alt+["), vec![actions::CODE_BLOCK_START]);
        assert_eq!(get("cmd+alt+]"), vec![actions::CODE_BLOCK_END]);
        assert_eq!(get("cmd+shift+t"), vec![actions::REOPEN_CLOSED_TAB]);
        assert_eq!(
            m.keystrokes_for(&actions::MOVE_TO_BEGINNING_OF_LINE)
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>(),
            vec!["cmd+left", "home"]
        );
    }
}
