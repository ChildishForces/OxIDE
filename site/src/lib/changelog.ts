import released from '../../content/changelog.json';

/**
 * What changed in each release, newest first, for the Changelog page: its
 * version, the day it was published, a line on what it is, and its changes
 * grouped under New, Improved and Fixed. They're read from OxIDE's GitHub
 * releases (`content/changelog.json`, from `npm run content`): to change
 * one's words, edit the release. Those up to 0.3.14 are written here.
 */
export interface Release {
  version: string;
  /** `2026-12-04`. */
  date: string;
  /** `alpha`, `beta`, or none for a stable release. */
  channel?: string;
  summary: string;
  changes?: ReadonlyArray<{ heading: string; items: ReadonlyArray<string> }>;
}

const WRITTEN: ReadonlyArray<Release> = [
  {
    version: '0.3.14',
    date: '2026-12-29',
    channel: 'alpha',
    summary:
      'Jujutsu repositories open in OxIDE, with the Commit window, log and pull requests, and an undo for what you do to them. Voice input types as you speak, and agents can use nearly every version control action.',
    changes: [
      {
        heading: 'New',
        items: [
          "Jujutsu (jj) repositories: describe, split and squash the current change in the Commit window; edit, squash, rebase, duplicate or abandon any change from the log; settle a change's conflicts there too; and work with bookmarks, remotes and patches. It runs the jj you have installed.",
          "GitHub's and GitLab's features in Jujutsu repositories: listing, reviewing and creating pull requests, and Open on GitHub.",
          'Undo Last Operation, and an Operations tab beside the log to go back to before anything that was done, in version control systems that record it, as Jujutsu does.',
          "Voice input types your words about a second after you say them, with a waveform in an agent's prompt to show it's hearing you. Send or Enter finishes what you're saying and sends it.",
          "Agents' tools cover nearly every version control action, in whichever system the project uses. Changes ask you first, unless brave mode is on.",
          "When a folder is in more than one version control system, OxIDE says which it's using and offers the other. Choose Version Control System… changes it later.",
        ],
      },
      {
        heading: 'Improved',
        items: [
          "The Push, Rebase, Squash, Conflicts and Remotes dialogs show the commits, files and remotes they're about, with a filter for long lists.",
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "A project's shared settings (.oxide/settings.toml) are no longer overwritten when you open the project or pull someone else's changes.",
          "Giving up a merge in a Lore repository no longer deletes new files or undoes changes the merge didn't touch.",
          "A picture someone else has locked says so while it's open, and locks are right again within about a minute of a Lore server restarting.",
          'When an agent saves a new picture over an old one and shows it again, you see the new one, and clicking it opens that one.',
        ],
      },
    ],
  },
  {
    version: '0.3.13',
    date: '2026-12-28',
    channel: 'alpha',
    summary:
      'OxIDE works with a second version control system: Lore, from Epic Games. Comparisons and blame are more accurate in Git, too.',
    changes: [
      {
        heading: 'New',
        items: [
          'Lore repositories work in the Commit window, the log, branches, diffs, change markers and the merge tool, through the lore you have installed.',
          "File locks, for files that can't be merged: a padlock in the Project view and a notice over the editor show who has a file, and you can Lock and Unlock it. In Lore repositories; Git has no locks.",
        ],
      },
      {
        heading: 'Improved',
        items: [
          "Resting on a line's annotation shows the whole commit message, not only its first line.",
          "Generate Commit Message no longer holds up the window while it reads your changes, and blaming a very large file no longer holds up the gutter's markers.",
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Blame credits whoever wrote a line, not whoever renamed the file.',
          'Comparing a file with a branch or tag shows that version of it, rather than the whole file as added, and a stashed file shows what it was before.',
        ],
      },
    ],
  },
  {
    version: '0.3.12',
    date: '2026-12-28',
    channel: 'alpha',
    summary:
      'Clearer buttons, and a Commit window with proper room for its message.',
    changes: [
      {
        heading: 'Improved',
        items: [
          "The commit message has a section of its own, which you resize by dragging the divider above it. The window's toolbar is in its header.",
          'Buttons have a clearer edge in light and dark, lighten as you use them and grow a little when pressed. Segmented controls and New Session match them.',
          "Space clicks a button when you let go of it, as macOS's own buttons do.",
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Checks that run after a commit always look at that commit, even when you make another straight after.',
        ],
      },
    ],
  },
  {
    version: '0.3.11',
    date: '2026-12-27',
    channel: 'alpha',
    summary:
      'A new look for buttons, and windows that come back where you left them.',
    changes: [
      {
        heading: 'New',
        items: [
          'Glass buttons throughout the IDE, lit by the colours around them.',
          "Each project's window opens where it was, at the size it had, and in full screen if it was.",
          "Rename a new agent session's worktree, and its branch, before you send the first message.",
        ],
      },
      {
        heading: 'Improved',
        items: [
          'IDE Internal Errors lists a repeated error once, with how many times it happened, and shows its whole backtrace to scroll, select and copy.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Icons on blue buttons are white, like their titles.',
          'A fault in a grammar rule that OxIDE recovers from no longer counts as an IDE error.',
          'On the iPhone app, the session search goes down with the keyboard.',
        ],
      },
    ],
  },
  {
    version: '0.3.10',
    date: '2026-12-26',
    channel: 'alpha',
    summary:
      'A small release for files and dialogs.',
    changes: [
      {
        heading: 'New',
        items: [
          'Paste files you copied in Finder or another app into the Project view.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          '"Don\'t ask again" sits beside a dialog\'s buttons.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Long text in dialogs wraps instead of running out of the box.',
        ],
      },
    ],
  },
  {
    version: '0.3.9',
    date: '2026-12-24',
    channel: 'alpha',
    summary:
      'Tidier dragging in the Project view, and easier clearing out of agent sessions.',
    changes: [
      {
        heading: 'New',
        items: [
          'Select several agent sessions, across projects, and delete them together.',
          'Files you drag in the Project view show beside the pointer.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Dragging several selected files takes all of them, whichever one you grab.',
          'An agent session whose folder has been deleted or moved no longer freezes OxIDE. It says so, and carries on once the folder is back.',
        ],
      },
    ],
  },
  {
    version: '0.3.8',
    date: '2026-12-23',
    channel: 'alpha',
    summary:
      'Drag files in and out of OxIDE.',
    changes: [
      {
        heading: 'New',
        items: [
          'Drag files from Finder or another app into the Project view to copy them there, and from the Project view out to other apps.',
          'The iPhone app says when OxIDE on your Mac is too new or too old for it, and which one to update.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "The mouse cursor always matches what's under it.",
        ],
      },
    ],
  },
  {
    version: '0.3.7',
    date: '2026-12-23',
    channel: 'alpha',
    summary:
      'Pictures in agent sessions open more smoothly, and the iPhone app can manage queued messages.',
    changes: [
      {
        heading: 'New',
        items: [
          'On your iPhone: see, edit, send and remove queued messages, collapse projects in the session list, and paste pictures and videos into a message.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          'The gallery opens out of the thumbnail you click and closes back into it, and its pictures slide as you go through them.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "The gallery's top bar no longer sits under the window's buttons.",
          "The iPhone app can stop an agent that's waiting for an answer, and its session search moves with the keyboard.",
        ],
      },
    ],
  },
  {
    version: '0.3.6',
    date: '2026-12-22',
    channel: 'alpha',
    summary:
      'A gallery for the pictures and videos in agent sessions, and tabs that stay open.',
    changes: [
      {
        heading: 'New',
        items: [
          "Click a picture or video in an agent session to open it large over the window, and go through the session's others with the arrow keys.",
          "On your iPhone, start a session in a recent project that isn't open on your Mac.",
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Tabs no longer close by themselves once you have more than ten. For a limit, set one in Settings ▸ Editor ▸ General ▸ Editor Tabs.',
          "A session's chat keeps its place when you switch tabs.",
          "The iPhone app plays videos you've already watched without fetching them from your Mac again.",
        ],
      },
    ],
  },
  {
    version: '0.3.5',
    date: '2026-12-21',
    channel: 'alpha',
    summary:
      "Apple's property lists and icons, and Godot's packs, open as what they are.",
    changes: [
      {
        heading: 'New',
        items: [
          'Property lists (.plist, .entitlements and the like) open with a key-value editor beside their XML, as in Xcode.',
          'Binary property lists open as XML and are saved as binary again.',
          'Apple icon files (.icns) open as images, with a menu of their sizes.',
          'Godot packs (.pck) list the files in them.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "The Terminal's text stays put at the bottom while you resize its panel.",
          'A table scrolled sideways no longer leaves a trail of its scrollbar.',
        ],
      },
    ],
  },
  {
    version: '0.3.4',
    date: '2026-12-20',
    channel: 'alpha',
    summary:
      'Pictures and videos on the iPhone app.',
    changes: [
      {
        heading: 'New',
        items: [
          'On your iPhone, pictures in a session open in a full-screen gallery, and videos play.',
        ],
      },
    ],
  },
  {
    version: '0.3.3',
    date: '2026-12-19',
    channel: 'alpha',
    summary:
      'The iPhone app grows up: start and run agent sessions from your phone, answer everything an agent asks, and see its previews, files and pictures. Agents can show you pictures and videos, too.',
    changes: [
      {
        heading: 'New',
        items: [
          'Start an agent session from your phone, in a worktree if you like, and choose its model and permission mode.',
          'Allow or refuse from your phone what agents ask OxIDE to run, build, debug or push.',
          "See an agent's live preview on your phone and change its device and appearance, and read the files the agent opens for you.",
          'Send pictures and videos from your phone, and see those in a session.',
          'Every chat in your recent projects is listed on the phone as soon as the app opens, with search, and a notice when a session needs you.',
          'Agents can show you pictures and videos in the chat, on your Mac and your phone: a screenshot of what they changed, say.',
          'A phone button in the title bar shows whether a phone is connected.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          'Pairing a phone is clearer: you choose what it may do in the same dialog, and the phone pairs only by scanning the code with its camera.',
          "On the phone, an agent's steps fold into one line, its questions come one at a time, tables are drawn as tables, and new words blur in as they arrive.",
          'The phone stays connected through a quick switch to another app, and Jump to Latest takes you to the end of a chat.',
          'Pictures and files you attach sit above your message, on the Mac and the phone.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Finishing a test run no longer crashes OxIDE.',
          "Files a plugin's language claims by name, or by their #! line, open as that language.",
          'A plugin can use at most 256 MB of memory. One that needs more is stopped, and the error says why.',
          'The phone keeps receiving replies after you reopen a session, long messages no longer drop its connection, and a plan waiting for approval shows whole.',
        ],
      },
    ],
  },
  {
    version: '0.3.2',
    date: '2026-12-15',
    channel: 'alpha',
    summary:
      'Smoother scrolling and drawing.',
    changes: [
      {
        heading: 'Improved',
        items: [
          'The Terminal scrolls smoothly, by the pixel rather than by the line.',
          "Settings scrolls at your display's full rate and resizes smoothly, keeping its place.",
          'Windows with long pop-up lists respond faster.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "Text that borrows characters from another font, such as symbols, no longer causes a stall when it's drawn again after a while.",
          'Scrolling a list with a line along its top no longer leaves ghosted rows.',
        ],
      },
    ],
  },
  {
    version: '0.3.1',
    date: '2026-12-15',
    channel: 'alpha',
    summary:
      'A quick follow-up to 0.3.0.',
    changes: [
      {
        heading: 'Improved',
        items: [
          'The iPhone app looks like OxIDE on the Mac.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Agent Sessions indents sessions under their project.',
        ],
      },
    ],
  },
  {
    version: '0.3.0',
    date: '2026-12-15',
    channel: 'alpha',
    summary:
      'Follow your coding agents from your iPhone, and plugins that can do much more. Long agent sessions are far smoother.',
    changes: [
      {
        heading: 'New',
        items: [
          "The OxIDE companion for iPhone: pair your phone, then follow your agents' sessions, answer their questions and send them messages. Your phone connects straight to your Mac, with no server in between, and it's off until you turn it on in Settings ▸ Tools ▸ Mobile Devices.",
          "Plugins can colour code: Rainbow Brackets is the example. You can change a plugin's colours in the Color Scheme settings.",
          "Plugins' inspections are listed in Settings ▸ Editor ▸ Inspections and work like OxIDE's own, with quick fixes, severities and suppression.",
          "Plugins' actions can show in context menus, Generate and the toolbar, and edit several files at once.",
          "Settings ▸ Plugins shows each plugin's icon, publisher, license and homepage. Plugins can depend on others, and say which versions of OxIDE they work with.",
          "A Monitors pill above an agent's prompt lists the commands it's watching in the background.",
        ],
      },
      {
        heading: 'Improved',
        items: [
          'Long agent sessions scroll smoothly and load without freezing, and replies arrive without slowing the chat.',
          "Agent Sessions shows each project's initials and colour, as the title bar does.",
          'The whole window does less work to lay itself out.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "Inspect Code and oxide inspect say when a run is incomplete, and why, including when a language server didn't answer in time.",
          "Fix All and Code Cleanup leave problems you've suppressed alone.",
          "Settings ▸ Editor ▸ Inspections shows its groups' names.",
          'Turning on, removing or installing a plugin does only what the page said it would.',
          'Holding Space on a link follows it once.',
        ],
      },
    ],
  },
  {
    version: '0.2.5',
    date: '2026-12-12',
    channel: 'alpha',
    summary:
      'Pull requests get a page of their own, agents can push and open them, and pictures show in agent chats.',
    changes: [
      {
        heading: 'New',
        items: [
          "Pull requests open as a page like GitHub's, with the conversation, reviewers and labels, status checks and the merge box.",
          'Agents can push a branch and create a pull request with your GitHub account. OxIDE asks you first, unless brave mode is on.',
          "Show Git blame after the line you're on: choose it in Settings ▸ Editor ▸ General ▸ Appearance.",
          'When GitHub refuses a token that lacks a permission, Grant Access with GitHub CLI… adds it for you.',
          'Pictures and videos you send an agent show as thumbnails in your message.',
          'A reference page for every tool OxIDE offers agents.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          "The Pull Requests list shows each one's author, labels and lines changed.",
          'Each tool window keeps its own size.',
          'Menus and dropdowns open from the corner by their button, and font pickers show each font in itself.',
          'Chinese, Japanese, Thai, Lao, Khmer and Burmese text wraps between words.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'Typing in the Project view finds files in closed folders, and its search field shows the caret and selection.',
          'Text you select in an agent chat stays selected and copies, and links there open.',
          'Back and Forward return to pictures and other files shown in a viewer.',
          'A tab you drop lands where the marker showed.',
          "Choosing an action from a branch's submenu with the mouse runs it.",
          "Clicking a dropdown's button again closes it.",
        ],
      },
    ],
  },
  {
    version: '0.2.4',
    date: '2026-12-09',
    channel: 'alpha',
    summary:
      'Better insight into language servers, better TypeScript 7 support, and shader previews for the web.',
    changes: [
      {
        heading: 'New',
        items: [
          'Language Services lists every language server with a log of its own, so one that stops tells you why.',
          'Shader previews draw WebGL and Three.js shaders, with textures and switches.',
          "New icons for many kinds of file: licenses, readmes, lock files, .env, Go's and JavaScript's project files, and more.",
        ],
      },
      {
        heading: 'Improved',
        items: [
          'TypeScript 7 has its full highlighting, picks up newly installed packages and tsconfig.json changes, and shows types and documentation in completion.',
          'Grammar checking knows over a thousand programming words, so sql, json and the like are no longer flagged.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'bun.lock opens without its trailing commas marked as errors.',
          "Blame problems show only when you asked for annotations. Annotate is off for files that aren't in a commit.",
        ],
      },
    ],
  },
  {
    version: '0.2.3',
    date: '2026-12-09',
    channel: 'alpha',
    summary:
      'Start agent sessions from any project.',
    changes: [
      {
        heading: 'New',
        items: [
          "Right-click a project in Agent Sessions to start a session there, whether it's this window's project or another.",
        ],
      },
    ],
  },
  {
    version: '0.2.2',
    date: '2026-12-08',
    channel: 'alpha',
    summary:
      'Fixes for tabs, and for agents that carry on by themselves.',
    changes: [
      {
        heading: 'Improved',
        items: [
          'Previewed files, such as Markdown and fonts, have a header with their details and the view switcher, so nothing floats over the text.',
          'When an agent starts work on its own, after something it was watching happens, the chat shows it as a turn of its own.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'The selected tab stays in view when a split narrows the tab bar.',
          'Files open in the editor group you last used, not only the one last focused.',
        ],
      },
    ],
  },
  {
    version: '0.2.1',
    date: '2026-12-08',
    channel: 'alpha',
    summary:
      'Agent sessions from every project in one place, notifications you can see, and a refreshed look. OxIDE is now under the Apache 2.0 license.',
    changes: [
      {
        heading: 'New',
        items: [
          'Agent Sessions lists the sessions of every recent project with the files each changed, and opens any of them in this window.',
          "Agents can write a summary of a session, or a commit message from the changes you've ticked.",
          'Notifications appear at the bottom right as they arrive.',
          'Markdown tables line up as you edit them, with menus for their rows and columns. Soft wrap leaves them whole.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          'The dark theme is darker, with new code colours.',
          "An agent's edit to a file is a line of its own that opens to its diff, and each finished turn ends with the files it changed.",
          'The find bar has its options inside the search field, and replace a click away.',
          'With Rust Glancer, Reformat Code follows your code style, and Optimize Imports removes unused imports.',
          "Agents that aren't installed are fetched with your project's own package manager.",
        ],
      },
      {
        heading: 'Fixed',
        items: [
          "The Terminal's contrast adjustment leaves Powerline symbols and box drawing alone.",
          'A fault in one grammar rule no longer stops grammar checking until you restart.',
        ],
      },
    ],
  },
  {
    version: '0.2.0',
    date: '2026-12-07',
    channel: 'alpha',
    summary:
      "The second alpha. Rust is now analyzed by Rust Glancer, a language server that keeps its index on disk and takes under 100 MB where rust-analyzer takes a gigabyte or more; rust-analyzer is a setting away. It also brings recent projects to the menu bar and the Dock, build pipelines, TypeScript 7 in projects that install it under another name, and fixes for zoom and the Window menu.",
    changes: [
      {
        heading: 'New',
        items: [
          'Rust Glancer, the Rust language server by default: downloaded once, asking first, unless you have it installed. Choose rust-analyzer in Settings ▸ Languages & Frameworks ▸ Rust. With Rust Glancer, problems show after you save rather than as you type; the Rust page compares the two.',
          'File ▸ Recent Projects, and your recent projects in the Dock icon\'s menu.',
          'Build pipelines: a run configuration whose steps run one after another in the Build window, each with its command, folder and variables, reordered by dragging.',
          'English (US) and English (UK) for spell checking, the system\'s by default.',
          'A new app icon.',
        ],
      },
      {
        heading: 'Improved',
        items: [
          "TypeScript 7 serves projects that install it under a name of their own, as VS Code does, and pnpm's layout is followed. TypeScript 6 beside it, for refactorings, starts the first time you ask for one rather than with the project.",
          'The Problems widget counts every severity, typos and grammar included, and a problem after a folded line no longer covers its fold.',
          "The Git Console gains soft wrap, Scroll to End, selectable text and file links, and Services says when it can't connect to Docker.",
          'SwiftUI previews of Mac views show their window, with its title bar and resize corner.',
          'The documentation: every language page made comprehensive, with screenshots in both themes and videos of the previews.',
        ],
      },
      {
        heading: 'Fixed',
        items: [
          'At zooms other than 100%: context menus and popups in the right place, secondary windows following the zoom, hairlines never thinner than a pixel, and popup rows staying where they are clicked.',
          "The Window menu no longer repeats macOS's own items each time you switch windows.",
          "The run widget's list chooses a configuration again.",
        ],
      },
    ],
  },
  {
    version: '0.1.0',
    date: '2026-12-04',
    channel: 'alpha',
    summary:
      "OxIDE's first alpha: an IDE in the spirit of IntelliJ, written from the ground up in Rust, for Macs with Apple Silicon on macOS 14 or later. It draws everything itself with its own GPU renderer, with no web view or virtual machine in the way, and it works the way IntelliJ does: the same keymap, menus, tool windows and commands. Rust comes first, and a dozen other languages and build tools come with it. It's early, so expect rough edges, and tell us what you find.",
    changes: [
      {
        heading: 'The IDE',
        items: [
          'An editor with multiple carets, folding, soft wrap, sticky lines, the minimap, inlay hints and bookmarks.',
          'Search Everywhere, Find Action, Go to Class, File and Symbol, Recent Files, and Find and Replace in Files.',
          "Completion with imports added for you, Parameter Info and Quick Documentation; context actions, quick fixes and IntelliJ's refactorings.",
          'Inspections and inspection profiles, the Problems tool window, spelling and grammar checks, and Local History.',
          'Tool windows in all six places, the Project view, the Terminal, Diagrams, scopes and file colours.',
        ],
      },
      {
        heading: 'Languages',
        items: [
          'Rust and Cargo first: rust-analyzer, the Cargo tool window and sync, Clippy, and inspections of your Cargo.toml.',
          'Profiles for Swift, SwiftPM and Xcode; Go; C# and .NET; Python; JavaScript and TypeScript; Java and Kotlin with Gradle or Maven; Docker; GitHub Actions and GitLab CI/CD; and Anchor and Solana.',
          "HTML, style sheets, JSON with JSON Schema, XML, Markdown and PlantUML, and IntelliJ's HTTP Client for .http files.",
        ],
      },
      {
        heading: 'Run, debug and test',
        items: [
          "Run configurations, the run widget and the gutter's ▶ markers.",
          'A debugger with conditional breakpoints, several sessions, watches, Evaluate Expression, Memory View and inline values.',
          'A test runner that reruns failed tests, and code coverage.',
        ],
      },
      {
        heading: 'Git',
        items: ['Committing from the Commit tool window, branches, the Git log, diffs, the merge tool, blame and change markers in the gutter.'],
      },
      {
        heading: 'Agents',
        items: [
          'Claude Code, or any agent that speaks the Agent Client Protocol, in a chat tab: review its changes with notes, undo them, or give it a worktree of its own.',
          "The IDE's own tools for agents over MCP (problems, symbols, rename, build and more), inside OxIDE and from a terminal with oxide mcp, and this documentation for agents to read.",
          'Voice Input, with Whisper running on your Mac: speak into the editor, a field or an agent\'s prompt.',
        ],
      },
      {
        heading: 'Previews',
        items: [
          'Live SwiftUI previews in the Preview tool window, on the device you choose, in light or dark.',
          'Shaders drawn live beside WGSL, GLSL and Metal files, their uniforms editable under the picture.',
          'Rendered previews for Markdown and other documents, CSV and TSV files as tables, and viewers for images, fonts and archives.',
        ],
      },
      {
        heading: 'Make it yours',
        items: [
          "IntelliJ's macOS keymap, or the keymaps of VS Code, Sublime Text, Eclipse, Xcode, Visual Studio and others.",
          'Importing your theme, font, editor options and shortcuts from VS Code, Cursor, Windsurf or a JetBrains IDE.',
          'Themes of your own, VoiceOver support, Safe Mode for projects you haven\'t trusted yet, and plugins written as WebAssembly components.',
        ],
      },
    ],
  },
];

const written = new Set(WRITTEN.map((r) => r.version));

export const CHANGELOG: ReadonlyArray<Release> = [
  ...(released as ReadonlyArray<Release>).filter((r) => !written.has(r.version)),
  ...WRITTEN,
];
