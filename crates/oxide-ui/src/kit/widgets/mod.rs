//! Standard widgets.

mod avatar;
mod basic;
mod button;
mod cards;
mod color_picker;
pub mod context_menu;
mod dialog;
mod disclosure;
pub mod doc_popup;
pub mod expansion;
pub mod fade;
pub mod fade_in;
pub mod find_action;
pub mod icon_bar;
mod inline_edit;
pub mod link;
mod list;
mod list_editor;
mod nav_item;
mod outline_table;
mod popup;
pub mod popup_button;
mod progress;
mod prose;
mod radio;
mod reorder;
mod scroll;
pub mod scrollbars;
pub mod search_field;
pub mod search_popup;
pub mod segmented;
pub mod shimmer;
mod slider;
mod split;
mod surface;
mod table;
mod tabs;
mod text_field;
pub mod toasts;
mod toggle;
mod waveform;

mod tooltip;
pub use avatar::Avatar;
pub use basic::{
    Callback, Hairline, Label, Panel, PanelDrag, PanelDragCallback, Spinner, ui_style,
};
pub use button::{Button, ButtonSize};
pub use cards::{CARD_ROW, Card, CardRow, IconBadge, Lead, Pill, Tag};
pub use color_picker::{ColorPicker, ColorWell, OnColor};
pub use context_menu::{ContextMenu, MenuEntry, MenuRow};
pub use dialog::{Dialog, DialogContent, DialogHeader};
pub use disclosure::{DISCLOSURE_ROW, Disclosure};
pub use doc_popup::{
    CodeStyler, DiagramRenderer, DocImage, DocLook, DocPopup, DocRow, DocRowKind, DocSelection,
    ImageLoader, ImagesArrived, render_rows,
};
pub use expansion::{Expansion, ExpansionView};
pub use fade::Fade;
pub use fade_in::FadeIn;
pub use find_action::{FindAction, FindActionEntry};
pub use icon_bar::IconBar;
pub use inline_edit::InlineEdit;
pub use link::Link;
pub use list::{ListView, ROW_HEIGHT, StyledRow};
pub use list_editor::{ListEditor, ListItems};
pub use nav_item::{NAV_ROW, NavItem};
pub use outline_table::{
    CellEditor, MemoryOutline, OutlineAct, OutlineModel, OutlineTable, SharedOutline,
};
pub use popup::{
    Accepted, OnAccept, POPUP_ROW, Popup, PopupItem, PopupList, draw_framed_popup, draw_popup,
    elide,
};
pub use popup_button::PopUpButton;
pub use progress::ProgressBar;
pub use prose::Prose;
pub use radio::RadioGroup;
pub use reorder::{DragHandle, HANDLE_W, ReorderStack};
pub use scroll::{Document, ScrollView, scroll_view};
pub use scrollbars::Scrollbars;
pub use search_field::{Caret, SearchField};
pub use search_popup::{
    SearchEvent, SearchItem, SearchOutbox, SearchPopup, SearchScope, SearchSection,
};
pub use segmented::SegmentedControl;
pub use shimmer::{Shimmer, ShimmerText};
pub use slider::Slider;
pub use split::{
    Axis, Side, SplitOptions, animate_pane_size, in_sized_pane, is_flex_visible,
    is_leading_visible, is_pane_visible, is_sliding, pane_size, set_flex_visible,
    set_leading_visible, set_pane_size, set_pane_visible, set_split_axis, set_split_gap,
    sized_trailing, split, split_axis, split_contents, split_view,
};
pub use surface::{MARGIN as SURFACE_MARGIN, OnInput, SurfaceInput, SurfaceView};
pub use table::{CellRef, MemoryTable, SharedModel, TableModel, TableSpot, TableView};
pub(crate) use tabs::draw_spinner;
pub use tabs::{
    COLUMN_W, CloseAllCallback, CloseButton, TAB_BAR_HEIGHT, TabBar, TabCallback, TabDrag,
    TabDragCallback, TabItem, TabMenuCallback, TabOverflow, TabPlacement, TabReorderCallback,
};
pub use text_field::{Completion, Completions, TextField};
pub use toasts::{Toast, ToastLevel, Toaster};
pub use toggle::{CHECK_BOX, Toggle, draw_check_box};
pub use tooltip::{RailTooltip, Tooltip};
pub use waveform::{Levels, Waveform};
