//! Cargo's and rustup's commands for the Terminal's completion (S12): their
//! subcommands, what each does and their usual options, as
//! `cargo --list` and `rustup help` describe them. Static data; nothing
//! runs.

use oxide_workbench::language::{ShellArgs, ShellCommand, ShellOption, ShellSubcommand};

macro_rules! opt {
    ($d:literal, $($n:literal),+) => {
        ShellOption { names: &[$($n),+], description: $d }
    };
}

/// Options most of Cargo's build commands take.
const PACKAGE: ShellOption = opt!("Package to build", "-p", "--package");
const WORKSPACE: ShellOption = opt!("All packages in the workspace", "--workspace");
const RELEASE: ShellOption = opt!(
    "Build in release mode, with optimizations",
    "-r",
    "--release"
);
const FEATURES: ShellOption = opt!(
    "Space or comma separated features to activate",
    "-F",
    "--features"
);
const ALL_FEATURES: ShellOption = opt!("Activate all available features", "--all-features");
const NO_DEFAULT: ShellOption = opt!(
    "Don't activate the `default` feature",
    "--no-default-features"
);
const TARGET: ShellOption = opt!("Build for the target triple", "--target");
const BIN: ShellOption = opt!("Only the named binary", "--bin");
const EXAMPLE: ShellOption = opt!("Only the named example", "--example");
const LIB: ShellOption = opt!("Only this package's library", "--lib");
const TESTS: ShellOption = opt!("All tests", "--tests");
const ALL_TARGETS: ShellOption = opt!("All targets", "--all-targets");
const JOBS: ShellOption = opt!("Number of parallel jobs", "-j", "--jobs");
const PROFILE: ShellOption = opt!("Build artifacts with the specified profile", "--profile");
const MESSAGE: ShellOption = opt!("Error format", "--message-format");

const BUILD: &[ShellOption] = &[
    PACKAGE,
    WORKSPACE,
    RELEASE,
    FEATURES,
    ALL_FEATURES,
    NO_DEFAULT,
    TARGET,
    BIN,
    EXAMPLE,
    LIB,
    TESTS,
    ALL_TARGETS,
    JOBS,
    PROFILE,
    MESSAGE,
];

const RUN: &[ShellOption] = &[
    PACKAGE,
    RELEASE,
    FEATURES,
    ALL_FEATURES,
    NO_DEFAULT,
    TARGET,
    BIN,
    EXAMPLE,
    PROFILE,
];

const TEST: &[ShellOption] = &[
    PACKAGE,
    WORKSPACE,
    RELEASE,
    FEATURES,
    ALL_FEATURES,
    NO_DEFAULT,
    TARGET,
    BIN,
    EXAMPLE,
    LIB,
    TESTS,
    ALL_TARGETS,
    opt!("Only the named integration test", "--test"),
    opt!("Only the documentation tests", "--doc"),
    opt!("Compile, but don't run tests", "--no-run"),
    opt!("Run all tests regardless of failure", "--no-fail-fast"),
];

const NEW: &[ShellOption] = &[
    opt!("Use a binary (application) template", "--bin"),
    opt!("Use a library template", "--lib"),
    opt!("Set the resulting package name", "--name"),
    opt!("Edition to set for the crate", "--edition"),
    opt!(
        "Initialize a new repository for this version control system",
        "--vcs"
    ),
];

const ADD: &[ShellOption] = &[
    opt!("Add as a development dependency", "--dev"),
    opt!("Add as a build dependency", "--build"),
    FEATURES,
    opt!("Mark the dependency as optional", "--optional"),
    opt!("Don't activate default features", "--no-default-features"),
    opt!("Filesystem path to the local crate to add", "--path"),
    opt!("Git repository location", "--git"),
    PACKAGE,
];

const SUBS: &[ShellSubcommand] = &[
    ShellSubcommand {
        names: &["build", "b"],
        description: "Compile the current package",
        options: BUILD,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["check", "c"],
        description: "Analyze the current package and report errors, but don't build object files",
        options: BUILD,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["run", "r"],
        description: "Run a binary or example of the local package",
        options: RUN,
        args: ShellArgs::Paths,
    },
    ShellSubcommand {
        names: &["test", "t"],
        description: "Run the tests",
        options: TEST,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["bench"],
        description: "Run the benchmarks",
        options: TEST,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["doc", "d"],
        description: "Build this package's and its dependencies' documentation",
        options: &[
            opt!("Open the docs in a browser after building them", "--open"),
            opt!("Don't build documentation for dependencies", "--no-deps"),
            PACKAGE,
            WORKSPACE,
            FEATURES,
            ALL_FEATURES,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["new"],
        description: "Create a new cargo package",
        options: NEW,
        args: ShellArgs::Folders,
    },
    ShellSubcommand {
        names: &["init"],
        description: "Create a new cargo package in an existing directory",
        options: NEW,
        args: ShellArgs::Folders,
    },
    ShellSubcommand {
        names: &["add"],
        description: "Add dependencies to a manifest file",
        options: ADD,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["remove", "rm"],
        description: "Remove dependencies from a manifest file",
        options: &[
            opt!("Remove from the development dependencies", "--dev"),
            opt!("Remove from the build dependencies", "--build"),
            PACKAGE,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["update"],
        description: "Update dependencies listed in Cargo.lock",
        options: &[
            opt!("Don't actually write the lockfile", "--dry-run"),
            opt!(
                "Update to the latest compatible versions only for these packages",
                "-p",
                "--package"
            ),
            opt!("Update to incompatible versions too", "--breaking"),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["clean"],
        description: "Remove the target directory",
        options: &[
            PACKAGE,
            RELEASE,
            opt!("Only the documentation", "--doc"),
            opt!(
                "Display what would be deleted without deleting anything",
                "-n",
                "--dry-run"
            ),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["fmt"],
        description: "Format all Rust files of the current crate",
        options: &[
            opt!("Run in 'check' mode", "--check"),
            opt!("Format all packages in the workspace", "--all"),
            PACKAGE,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["clippy"],
        description: "Check a package to catch common mistakes and improve your Rust code",
        options: &[
            PACKAGE,
            WORKSPACE,
            ALL_TARGETS,
            ALL_FEATURES,
            RELEASE,
            opt!("Apply suggestions automatically", "--fix"),
            opt!("Run only on the given package", "--no-deps"),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["fix"],
        description: "Automatically fix lint warnings reported by rustc",
        options: &[
            opt!(
                "Fix code even if the working directory is dirty",
                "--allow-dirty"
            ),
            opt!("Fix in preparation for the next edition", "--edition"),
            PACKAGE,
            ALL_TARGETS,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["tree"],
        description: "Display a tree visualization of a dependency graph",
        options: &[
            opt!(
                "Show the inverted dependencies of the specified package",
                "-i",
                "--invert"
            ),
            opt!("Maximum display depth", "--depth"),
            opt!(
                "Show only dependencies which come in multiple versions",
                "-d",
                "--duplicates"
            ),
            PACKAGE,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["install"],
        description: "Install a Rust binary",
        options: &[
            opt!("Filesystem path to local crate to install from", "--path"),
            opt!("Git URL to install the specified crate from", "--git"),
            opt!("Specify a version to install", "--version"),
            opt!(
                "Force overwriting existing crates or binaries",
                "-f",
                "--force"
            ),
            opt!("Install with the exact versions in Cargo.lock", "--locked"),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["uninstall"],
        description: "Remove a Rust binary",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["search"],
        description: "Search the registry for crates",
        options: &[opt!("Limit the number of results", "--limit")],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["publish"],
        description: "Package and upload a package to the registry",
        options: &[
            opt!("Perform all checks without uploading", "-n", "--dry-run"),
            opt!(
                "Allow dirty working directories to be packaged",
                "--allow-dirty"
            ),
            PACKAGE,
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["package"],
        description: "Assemble the local package into a distributable tarball",
        options: &[opt!(
            "Print files included in a package without making one",
            "-l",
            "--list"
        )],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["metadata"],
        description: "Output the resolved dependencies of a package in machine-readable format",
        options: &[
            opt!(
                "Output information only about the workspace members",
                "--no-deps"
            ),
            opt!("Format version", "--format-version"),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["vendor"],
        description: "Vendor all dependencies for a project locally",
        options: &[],
        args: ShellArgs::Folders,
    },
    ShellSubcommand {
        names: &["login"],
        description: "Log in to a registry",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["generate-lockfile"],
        description: "Generate the lockfile for a package",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["rustc"],
        description: "Compile a package, and pass extra options to the compiler",
        options: BUILD,
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["rustdoc"],
        description: "Build a package's documentation, using specified custom flags",
        options: BUILD,
        args: ShellArgs::Nothing,
    },
];

const TOOLCHAIN_SUBS: &[ShellSubcommand] = &[
    ShellSubcommand {
        names: &["update"],
        description: "Update Rust toolchains and rustup",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["default"],
        description: "Set the default toolchain",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["toolchain"],
        description: "Modify or query the installed toolchains",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["target"],
        description: "Modify a toolchain's supported targets",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["component"],
        description: "Modify a toolchain's installed components",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["override"],
        description: "Modify toolchain overrides for directories",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["show"],
        description: "Show the active and installed toolchains or profiles",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["run"],
        description: "Run a command with an environment configured for a given toolchain",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["which"],
        description: "Display which binary will be run for a given command",
        options: &[],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["doc"],
        description: "Open the documentation for the current toolchain",
        options: &[
            opt!("The standard library API documentation", "--std"),
            opt!("The Rust Programming Language book", "--book"),
        ],
        args: ShellArgs::Nothing,
    },
    ShellSubcommand {
        names: &["self"],
        description: "Modify the rustup installation",
        options: &[],
        args: ShellArgs::Nothing,
    },
];

/// Cargo's and rustup's commands.
pub fn commands() -> Vec<ShellCommand> {
    vec![
        ShellCommand {
            name: "cargo",
            description: "Rust's package manager",
            subcommands: SUBS,
            options: &[
                opt!("Use verbose output", "-v", "--verbose"),
                opt!("Do not print cargo log messages", "-q", "--quiet"),
                opt!("Run without accessing the network", "--offline"),
                opt!("Assert that Cargo.lock will remain unchanged", "--locked"),
                opt!("Path to Cargo.toml", "--manifest-path"),
                opt!("Change to this directory before doing anything", "-C"),
                opt!("Print help", "-h", "--help"),
                opt!("Print version info and exit", "-V", "--version"),
            ],
            args: ShellArgs::Nothing,
        },
        ShellCommand {
            name: "rustup",
            description: "The Rust toolchain installer",
            subcommands: TOOLCHAIN_SUBS,
            options: &[
                opt!("Enable verbose output", "-v", "--verbose"),
                opt!("Disable progress output", "-q", "--quiet"),
                opt!("Print help", "-h", "--help"),
            ],
            args: ShellArgs::Nothing,
        },
    ]
}
