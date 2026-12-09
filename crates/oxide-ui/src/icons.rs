//! The platform's icons (D-112): IntelliJ's New UI set (Apache-2.0, see
//! `icons/README.md`), parsed once on first use. Language-specific file
//! icons come from Language Profiles.

use std::sync::OnceLock;

use oxide_render::Icon;

macro_rules! icon {
    ($name:ident, $file:literal) => {
        pub fn $name() -> &'static Icon {
            static ICON: OnceLock<Icon> = OnceLock::new();
            ICON.get_or_init(|| {
                Icon::from_svg(include_bytes!(concat!("../icons/", $file)))
                    .expect(concat!("valid SVG: ", $file))
            })
        }
    };
}

icon!(folder, "folder.svg");
icon!(module, "module.svg");
// A person: a declaration's author in its hints (D-481).
icon!(general_user, "generalUser.svg");
// Folders' kinds (D-382): sources, tests, resources, generated, excluded.
icon!(source_root, "sourceRoot.svg");
icon!(test_root, "testRoot.svg");
icon!(resources_root, "resourcesRoot.svg");
icon!(test_resources_root, "testResourcesRoot.svg");
icon!(generated_source, "generatedSource.svg");
icon!(exclude_root, "excludeRoot.svg");
icon!(chevron_right, "chevronRight.svg");
icon!(chevron_down, "chevronDown.svg");
icon!(chevron_up, "chevronUp.svg");
// OxIDE's own (D-215): render / edit a doc comment.
icon!(doc_read, "docRead.svg");
icon!(doc_edit, "docEdit.svg");
icon!(edit, "edit.svg");
// A page and a pencil: Scratches and Consoles (S12), OxIDE's own.
icon!(scratches, "scratches.svg");
icon!(attach, "attach.svg");
icon!(microphone, "microphone.svg");
icon!(picture, "picture.svg");
icon!(queued, "queued.svg");
icon!(arrow_down, "arrowDown.svg");
icon!(revert_change, "revertChange.svg");
// « (a merge: take theirs into the result, D-308).
icon!(apply_change_left, "applyChangeLeft.svg");
icon!(apply_not_conflicts, "applyNotConflicts.svg");
icon!(apply_not_conflicts_left, "applyNotConflictsLeft.svg");
icon!(apply_not_conflicts_right, "applyNotConflictsRight.svg");
icon!(magic_resolve, "magicResolve.svg");
// The Problems window's severities (D-309).
icon!(problem_error, "problemError.svg");
icon!(problem_warning, "problemWarning.svg");
// Weak warnings and typos (D-710): OxIDE's own, in the same shapes.
icon!(problem_weak_warning, "problemWeakWarning.svg");
icon!(problem_typo, "problemTypo.svg");
// The branch widget and its popup (D-317): IntelliJ's expui `vcs/commit`,
// `changesUpdate@12x12`, `changesPush@12x12`, `general/history`,
// `status/warning`, `actions/checked`; OpenIDEA's `currentBranch`,
// `favorite`, `notFavorite` and `tag`.
icon!(vcs_commit, "vcsCommit.svg");
icon!(vcs_incoming, "vcsIncoming.svg");
icon!(vcs_outgoing, "vcsOutgoing.svg");
icon!(general_history, "generalHistory.svg");
icon!(status_warning, "statusWarning.svg");
icon!(actions_checked, "actionsChecked.svg");
// The test runner's Rerun Automatically (D-634): `actions/rerunAutomatically`.
icon!(rerun_automatically, "rerunAutomatically.svg");
icon!(vcs_current_branch, "vcsCurrentBranch.svg");
icon!(vcs_favorite, "vcsFavorite.svg");
icon!(vcs_not_favorite, "vcsNotFavorite.svg");
icon!(vcs_tag, "vcsTag.svg");
// The Settings window's Back and Forward, and its scope notes (D-324):
// IntelliJ's expui `general/left`, `general/right`, `status/info`.
icon!(general_left, "generalLeft.svg");
icon!(general_right, "generalRight.svg");
icon!(status_info, "statusInfo.svg");
// The Notifications tool window (D-326): IntelliJ's expui
// `toolwindows/notifications` (20×20) and `status/error`.
icon!(tool_window_notifications, "toolWindowNotifications.svg");
icon!(status_error, "statusError.svg");
icon!(tool_window_structure, "toolWindowStructure.svg");
icon!(tool_window_hierarchy, "toolWindowHierarchy.svg");
icon!(text, "text.svg");
icon!(unknown, "unknown.svg");
icon!(json, "json.svg");
icon!(markdown, "markdown.svg");
icon!(toml, "toml.svg");
icon!(yaml, "yaml.svg");
icon!(xml, "xml.svg");
icon!(html, "html.svg");
icon!(css, "css.svg");
icon!(script, "javaScript.svg");
icon!(shell, "shell.svg");
icon!(image, "image.svg");
icon!(archive, "archive.svg");
// Font files (D-547): IntelliJ's expui `fileTypes/font`.
icon!(font, "font.svg");
icon!(config, "config.svg");
icon!(editor_config, "editorConfig.svg");
// Tool window stripe buttons (20×20).
icon!(tool_window_project, "toolWindowProject.svg");
icon!(tool_window_problems, "toolWindowProblems.svg");
icon!(tool_window_find, "toolWindowFind.svg");
icon!(tool_window_terminal, "toolWindowTerminal.svg");
icon!(tool_window_run, "toolWindowRun.svg");
// Tabs' close button, and as hovered (a 13 % circle behind it).
icon!(close_small, "closeSmall.svg");
// Find and replace (D-191): inline buttons in the search field (16×16),
// and the popup's filter and pin.
icon!(inline_match_case, "inlineMatchCase.svg");
icon!(inline_words, "inlineWords.svg");
icon!(inline_regex, "inlineRegex.svg");
icon!(inline_new_line, "inlineNewLine.svg");
icon!(inline_search_history, "inlineSearchHistory.svg");
icon!(inline_preserve_case, "inlinePreserveCase.svg");
icon!(inline_close, "inlineClose.svg");
icon!(inline_browse, "inlineBrowse.svg");
icon!(general_filter, "generalFilter.svg");
// The Structure window's sorting and fields (S23), OxIDE's own drawings.
icon!(sort_alphabetically, "sortAlphabetically.svg");
icon!(show_fields, "showFields.svg");
icon!(general_pin, "generalPin.svg");
icon!(general_pin_selected, "generalPinSelected.svg");
icon!(split_right, "splitRight.svg");
icon!(split_down, "splitDown.svg");
icon!(preview, "preview.svg");
// A previewed file's view switcher in its tab row (D-1095): IntelliJ's
// expui `general/editorOnly`, `editorPreview`, `editorPreviewVertical`
// and `previewOnly`.
icon!(editor_only, "editorOnly.svg");
icon!(editor_preview, "editorPreview.svg");
icon!(editor_preview_vertical, "editorPreviewVertical.svg");
icon!(preview_only, "previewOnly.svg");
icon!(help, "help.svg");
icon!(more_vertical, "moreVertical.svg");
icon!(hide, "hide.svg");
icon!(locate, "locate.svg");
icon!(visibility_public, "visibilityPublic.svg");
icon!(visibility_restricted, "visibilityRestricted.svg");
icon!(visibility_private, "visibilityPrivate.svg");
icon!(close_small_hovered, "closeSmallHovered.svg");
// The gutter's run marker (14×14, D-142).
icon!(gutter_run, "gutterRun.svg");
// Git (D-154): the Commit and Git tool windows, and toolbar actions.
icon!(tool_window_commit, "toolWindowCommit.svg");
icon!(tool_window_pull_requests, "toolWindowPullRequests.svg");
icon!(tool_window_vcs, "toolWindowVcs.svg");
icon!(vcs_revert, "vcsRevert.svg");
icon!(vcs_diff, "vcsDiff.svg");
icon!(vcs_fetch, "vcsFetch.svg");
icon!(vcs_push, "vcsPush.svg");
icon!(vcs_update, "vcsUpdate.svg");
icon!(refresh, "refresh.svg");
// Export (D-712): OxIDE's own, in the same style.
icon!(export, "export.svg");
icon!(general_add, "generalAdd.svg");
icon!(bookmark, "bookmark.svg");
icon!(tool_window_build, "toolWindowBuild.svg");
// OxIDE's own (D-896): a box with a ▶, for the Services tool window.
icon!(tool_window_services, "toolWindowServices.svg");
icon!(
    tool_window_language_services,
    "toolWindowLanguageServices.svg"
);
icon!(run_restart, "runRestart.svg");
icon!(tool_window_endpoints, "toolWindowEndpoints.svg");
icon!(endpoint, "endpoint.svg");
icon!(soft_wrap, "softWrap.svg");
icon!(vcs_branch, "vcsBranch.svg");
icon!(tool_window_agents, "toolWindowAgents.svg");
icon!(general_remove, "generalRemove.svg");
icon!(general_copy, "generalCopy.svg");
icon!(general_move_up, "generalMoveUp.svg");
// A plain upward arrow: send a prompt (D-262).
icon!(arrow_up, "arrowUp.svg");
// A padlock, shut and open: an agent's permission mode (D-272).
icon!(lock, "lock.svg");
icon!(unlock, "unlock.svg");
icon!(general_move_down, "generalMoveDown.svg");
icon!(run_rerun, "runRerun.svg");
icon!(run_rerun_on_fill, "runRerunOnFill.svg");
icon!(run_stop_on_fill, "runStopOnFill.svg");
icon!(general_search, "generalSearch.svg");
icon!(general_scroll_down, "generalScrollDown.svg");
// The image and font viewers' toolbar (D-544): OpenIDEA's zoomIn, zoomOut
// and actualZoom (dark), and OxIDE's own fit.
icon!(general_zoom_in, "generalZoomIn.svg");
icon!(general_zoom_out, "generalZoomOut.svg");
icon!(general_actual_zoom, "generalActualZoom.svg");
icon!(general_fit_content, "generalFitContent.svg");
icon!(general_delete, "generalDelete.svg");
icon!(general_settings, "generalSettings.svg");
// The Problems window's toolbar (D-445): IntelliJ's `general/show` (View
// Options) and `codeInsight/intentionBulb` (Show Quick Fixes).
icon!(general_show, "generalShow.svg");
icon!(intention_bulb, "intentionBulb.svg");
// The bulb when a quick fix is there (D-515): `codeInsight/quickfixBulb`.
icon!(quickfix_bulb, "quickfixBulb.svg");
icon!(test_passed, "testPassed.svg");
icon!(test_failed, "testFailed.svg");
icon!(test_error, "testError.svg");
icon!(test_ignored, "testIgnored.svg");
icon!(test_not_run, "testNotRunYet.svg");
icon!(test_terminated, "testTerminated.svg");
icon!(run_restart_failed, "runRestartFailedTests.svg");
icon!(general_expand_all, "generalExpandAll.svg");
icon!(general_collapse_all, "generalCollapseAll.svg");
// Call Hierarchy's Callers and Callees (D-596).
icon!(hierarchy_supertypes, "hierarchySupertypes.svg");
icon!(hierarchy_subtypes, "hierarchySubtypes.svg");
// Gutter checkboxes (D-602): OxIDE's own.
icon!(gutter_checkbox_on, "gutterCheckboxOn.svg");
icon!(gutter_checkbox_off, "gutterCheckboxOff.svg");
// Partly ticked (D-653: a change in a commit diff), and room kept.
icon!(gutter_checkbox_partial, "gutterCheckboxPartial.svg");
icon!(gutter_blank, "gutterBlank.svg");
icon!(gutter_note, "gutterNote.svg");
icon!(gutter_run_success, "gutterRunSuccess.svg");
icon!(gutter_run_error, "gutterRunError.svg");
// What implements what (D-482): IntelliJ's `gutter/implementingMethod`,
// `implementedMethod`, `overridingMethod` and `overridenMethod`.
icon!(gutter_implementing, "gutterImplementing.svg");
icon!(gutter_implemented, "gutterImplemented.svg");
icon!(gutter_overriding, "gutterOverriding.svg");
icon!(gutter_overridden, "gutterOverridden.svg");
// The debugger (D-167): its tool window and toolbar.
icon!(tool_window_debug, "toolWindowDebug.svg");
icon!(run_run, "runRun.svg");
icon!(run_debug, "runDebug.svg");
icon!(run_resume, "runResume.svg");
icon!(run_pause, "runPause.svg");
icon!(run_stop, "runStop.svg");
icon!(run_step_over, "runStepOver.svg");
icon!(run_step_into, "runStepInto.svg");
icon!(run_step_out, "runStepOut.svg");
icon!(run_to_cursor, "runRunToCursor.svg");
icon!(run_evaluate, "runEvaluateExpression.svg");
icon!(run_view_breakpoints, "runViewBreakpoints.svg");
// S14: Mute Breakpoints, Show Execution Point, Attach to Process, the
// watches' icon, Run with Coverage and the Coverage tool window.
icon!(run_mute_breakpoints, "runMuteBreakpoints.svg");
icon!(run_show_current_frame, "runShowCurrentFrame.svg");
icon!(run_attach_to_process, "runAttachToProcess.svg");
icon!(debugger_watch, "debuggerWatch.svg");
icon!(run_with_coverage, "runWithCoverage.svg");
icon!(tool_window_coverage, "toolWindowCoverage.svg");

/// The generic icon for a file named `name` (by extension, or a few well
/// known names), as IntelliJ's file types do.
pub fn for_file(name: &str) -> &'static Icon {
    let lower = name.to_ascii_lowercase();
    if lower == ".editorconfig" {
        return editor_config();
    }
    if lower.starts_with(".git")
        || lower.starts_with(".env")
        || (lower.starts_with('.') && lower.ends_with("rc"))
    {
        return config();
    }
    let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "txt" | "text" | "log" | "lock" | "" => text(),
        "json" | "jsonc" | "json5" => json(),
        "md" | "markdown" => markdown(),
        "toml" => toml(),
        "yaml" | "yml" => yaml(),
        "xml" | "plist" => xml(),
        "html" | "htm" => html(),
        "css" | "scss" | "less" => css(),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => script(),
        "sh" | "bash" | "zsh" | "fish" => shell(),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "webp" | "bmp" => image(),
        // Zip and its kin: what the archive viewer opens (D-546).
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "jar" | "war" | "ear" | "whl"
        | "epub" | "nupkg" | "vsix" | "apk" | "aar" | "xpi" => archive(),
        // What the font viewer opens, and the web's fonts (D-547).
        "ttf" | "otf" | "ttc" | "otc" | "woff" | "woff2" => font(),
        "ini" | "cfg" | "conf" | "properties" | "env" => config(),
        _ => unknown(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_parses_and_files_map_by_extension() {
        for i in [
            folder(),
            scratches(),
            module(),
            chevron_right(),
            chevron_down(),
            text(),
            unknown(),
            json(),
            markdown(),
            toml(),
            yaml(),
            xml(),
            html(),
            css(),
            script(),
            shell(),
            image(),
            archive(),
            font(),
            config(),
            editor_config(),
        ] {
            assert_eq!(i.size(), (16.0, 16.0));
        }
        assert_eq!(for_file("README.md"), markdown());
        assert_eq!(for_file("Settings.TOML"), toml());
        assert_eq!(for_file(".gitignore"), config());
        assert_eq!(for_file("LICENSE"), text());
        assert_eq!(for_file("book.epub"), archive());
        assert_eq!(for_file("Inter-Regular.TTF"), font());
        assert_eq!(for_file("Family.ttc"), font());
        assert_eq!(for_file("pkg-1.0-py3-none-any.whl"), archive());
        assert_eq!(for_file("thing.weird"), unknown());
    }
}
