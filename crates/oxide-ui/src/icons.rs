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
// A Markdown field's formatting toolbar (a pull request's comment box,
// D-1148), OxIDE's own, after GitHub's: heading, bold, italic, quote, code,
// link; numbered, bulleted and task lists; mention and reference.
icon!(md_heading, "mdHeading.svg");
icon!(md_bold, "mdBold.svg");
icon!(md_italic, "mdItalic.svg");
icon!(md_quote, "mdQuote.svg");
icon!(md_code, "mdCode.svg");
icon!(md_link, "mdLink.svg");
icon!(md_list_numbered, "mdListNumbered.svg");
icon!(md_list_bulleted, "mdListBulleted.svg");
icon!(md_list_task, "mdListTask.svg");
icon!(md_mention, "mdMention.svg");
icon!(md_reference, "mdReference.svg");
// A page and a pencil: Scratches and Consoles (S12), OxIDE's own.
icon!(scratches, "scratches.svg");
icon!(attach, "attach.svg");
icon!(microphone, "microphone.svg");
// A phone (pairing the mobile companion), OxIDE's own.
icon!(phone, "phone.svg");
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
// OpenIDEA's file-type icons (Apache-2.0, `icons/fileTypes/`, D-1128):
// files known by their name (a license, a readme, a lock file), documents,
// and languages no OxIDE language crate supports yet, by extension.
icon!(file_license, "fileTypes/license.svg");
icon!(file_readme, "fileTypes/readme.svg");
icon!(file_lock, "fileTypes/lock.svg");
icon!(file_log, "fileTypes/log.svg");
icon!(file_pdf, "fileTypes/pdf.svg");
icon!(file_word, "fileTypes/word.svg");
icon!(file_asciidoc, "fileTypes/asciidoc.svg");
icon!(file_clojure, "fileTypes/clojure.svg");
icon!(file_cmake, "fileTypes/cmake.svg");
icon!(file_d, "fileTypes/d.svg");
icon!(file_elixir, "fileTypes/elixir.svg");
icon!(file_erlang, "fileTypes/erlang.svg");
icon!(file_freemarker, "fileTypes/freemarker.svg");
icon!(file_fsharp, "fileTypes/fsharp.svg");
icon!(file_gdscript, "fileTypes/gdscript.svg");
icon!(file_gdshader, "fileTypes/gdshader.svg");
icon!(file_godot, "fileTypes/godot.svg");
icon!(file_gherkin, "fileTypes/gherkin.svg");
icon!(file_haskell, "fileTypes/haskell.svg");
icon!(file_jsp, "fileTypes/jsp.svg");
icon!(file_julia, "fileTypes/julia.svg");
icon!(file_latex, "fileTypes/latex.svg");
icon!(file_objective_c, "fileTypes/objectiveC.svg");
icon!(file_objective_cpp, "fileTypes/objectiveCpp.svg");
icon!(file_ocaml, "fileTypes/ocaml.svg");
icon!(file_odin, "fileTypes/odin.svg");
icon!(file_prisma, "fileTypes/prisma.svg");
icon!(file_r, "fileTypes/r.svg");
icon!(file_razor, "fileTypes/razor.svg");
icon!(file_slint, "fileTypes/slint.svg");
icon!(file_typst, "fileTypes/typst.svg");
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
// A plugin without an icon of its own (Settings ▸ Plugins): IntelliJ's
// expui `nodes/plugin`.
icon!(plugin, "plugin.svg");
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
// A file someone else has locked.
icon!(lock_other, "lockOther.svg");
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

/// The icon for a file known by its name rather than its type (D-1128):
/// a license (`LICENSE`, `LICENSE-MIT`, `COPYING.txt`), a readme without
/// a markup extension, a lock file. Asked before the file's type, so
/// `LICENSE.md` is a license and not Markdown, as OpenIDEA's names are.
pub fn for_file_name(name: &str) -> Option<&'static Icon> {
    let lower = name.to_ascii_lowercase();
    let license = ["license", "licence", "copying"].iter().any(|base| {
        lower.strip_prefix(base).is_some_and(|rest| {
            rest.is_empty()
                || matches!(rest, ".md" | ".txt" | ".rst")
                || rest.strip_prefix('-').is_some_and(|r| {
                    !r.is_empty()
                        && r.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                })
        })
    });
    if license {
        Some(file_license())
    } else if matches!(lower.as_str(), "readme" | "readme.txt") {
        Some(file_readme())
    } else if lower.ends_with(".lock") || lower.ends_with(".lockb") {
        Some(file_lock())
    } else if lower == "cmakelists.txt" {
        Some(file_cmake())
    } else {
        None
    }
}

/// The generic icon for a file named `name` (by extension, or a few well
/// known names), as IntelliJ's file types do.
pub fn for_file(name: &str) -> &'static Icon {
    if let Some(icon) = for_file_name(name) {
        return icon;
    }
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
        "txt" | "text" | "" => text(),
        "log" => file_log(),
        "pdf" => file_pdf(),
        "doc" | "docx" | "rtf" | "odt" => file_word(),
        "json" | "jsonc" | "json5" => json(),
        "md" | "markdown" => markdown(),
        "toml" => toml(),
        "yaml" | "yml" => yaml(),
        "xml" | "plist" | "entitlements" | "stringsdict" | "xcprivacy" | "mobileconfig"
        | "webloc" => xml(),
        "html" | "htm" => html(),
        "css" | "scss" | "less" => css(),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => script(),
        "sh" | "bash" | "zsh" | "fish" => shell(),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "icns" | "webp" | "bmp" => image(),
        // Zip and its kin: what the archive viewer opens (D-546).
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "jar" | "war" | "ear" | "whl"
        | "epub" | "nupkg" | "vsix" | "apk" | "aar" | "xpi" | "pck" => archive(),
        // What the font viewer opens, and the web's fonts (D-547).
        "ttf" | "otf" | "ttc" | "otc" | "woff" | "woff2" => font(),
        "ini" | "cfg" | "conf" | "properties" | "env" => config(),
        // Languages without a language crate yet (D-1128), by OpenIDEA's
        // extensions; a crate that comes for one contributes its own.
        "adoc" | "asciidoc" => file_asciidoc(),
        "clj" | "cljs" | "cljc" | "cljd" | "edn" => file_clojure(),
        "cmake" => file_cmake(),
        "d" | "di" => file_d(),
        "ex" | "exs" => file_elixir(),
        "erl" | "hrl" | "escript" => file_erlang(),
        "ftl" | "ftlh" | "ftlx" => file_freemarker(),
        "fs" | "fsi" | "fsx" => file_fsharp(),
        "gd" => file_gdscript(),
        "gdshader" | "gdshaderinc" => file_gdshader(),
        "tscn" | "tres" | "godot" => file_godot(),
        "feature" => file_gherkin(),
        "hs" | "lhs" | "hs-boot" | "hsig" => file_haskell(),
        "jsp" | "jspx" | "jspf" => file_jsp(),
        "jl" => file_julia(),
        "tex" | "ltx" | "sty" | "cls" | "bib" => file_latex(),
        "m" => file_objective_c(),
        "mm" => file_objective_cpp(),
        "ml" | "mli" | "mll" | "mly" => file_ocaml(),
        "odin" => file_odin(),
        "prisma" => file_prisma(),
        "r" => file_r(),
        "cshtml" | "razor" => file_razor(),
        "slint" => file_slint(),
        "typ" => file_typst(),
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
            file_license(),
            file_readme(),
            file_lock(),
            file_log(),
            file_pdf(),
            file_word(),
            file_asciidoc(),
            file_clojure(),
            file_cmake(),
            file_d(),
            file_elixir(),
            file_erlang(),
            file_freemarker(),
            file_fsharp(),
            file_gdscript(),
            file_gdshader(),
            file_godot(),
            file_gherkin(),
            file_haskell(),
            file_jsp(),
            file_julia(),
            file_latex(),
            file_objective_c(),
            file_objective_cpp(),
            file_ocaml(),
            file_odin(),
            file_prisma(),
            file_r(),
            file_razor(),
            file_slint(),
            file_typst(),
        ] {
            assert_eq!(i.size(), (16.0, 16.0));
        }
        assert_eq!(for_file("README.md"), markdown());
        assert_eq!(for_file("Settings.TOML"), toml());
        assert_eq!(for_file(".gitignore"), config());
        assert_eq!(for_file("LICENSE"), file_license());
        for name in [
            "LICENSE-MIT",
            "LICENCE.txt",
            "license.md",
            "COPYING",
            "LICENSE-APACHE",
        ] {
            assert_eq!(for_file_name(name), Some(file_license()), "{name}");
        }
        for name in ["LICENSES", "license.rs", "licensed.txt", "LICENSE-"] {
            assert_eq!(for_file_name(name), None, "{name}");
        }
        assert_eq!(for_file("README"), file_readme());
        assert_eq!(for_file("README.md"), markdown());
        assert_eq!(for_file("yarn.lock"), file_lock());
        assert_eq!(for_file("bun.lockb"), file_lock());
        assert_eq!(for_file("CMakeLists.txt"), file_cmake());
        assert_eq!(for_file("notes.txt"), text());
        assert_eq!(for_file("server.log"), file_log());
        assert_eq!(for_file("Spec.PDF"), file_pdf());
        assert_eq!(for_file("letter.docx"), file_word());
        assert_eq!(for_file("Main.hs"), file_haskell());
        assert_eq!(for_file("mix.exs"), file_elixir());
        assert_eq!(for_file("AppDelegate.m"), file_objective_c());
        assert_eq!(for_file("paper.typ"), file_typst());
        assert_eq!(for_file("book.epub"), archive());
        assert_eq!(for_file("Inter-Regular.TTF"), font());
        assert_eq!(for_file("Family.ttc"), font());
        assert_eq!(for_file("pkg-1.0-py3-none-any.whl"), archive());
        assert_eq!(for_file("thing.weird"), unknown());
    }
}
