// Generated from intellij-rust's `CargoOptions.kt` (MIT; see
// `src/refactor/LICENSE-intellij-rust`), itself generated from Cargo's
// documentation. Modified: Kotlin's enum as Rust tables.

/// A Cargo command: name, description, and options (long name without
/// `--`, description).
pub type Command = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

pub const CARGO_COMMANDS: &[Command] = &[
    (
        "bench",
        "Execute benchmarks of a package",
        &[
            ("no-run", "Compile, but don’t run benchmarks"),
            ("no-fail-fast", "Run all benchmarks regardless of failure"),
            ("package", "Benchmark only the specified packages"),
            ("workspace", "Benchmark all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Benchmark the package’s library"),
            ("bin", "Benchmark the specified binary"),
            ("bins", "Benchmark all binary targets"),
            ("example", "Benchmark the specified example"),
            ("examples", "Benchmark all example targets"),
            ("test", "Benchmark the specified integration test"),
            (
                "tests",
                "Benchmark all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Benchmark the specified benchmark"),
            (
                "benches",
                "Benchmark all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Benchmark all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Benchmark for the given architecture"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "build",
        "Compile the current package",
        &[
            ("package", "Build only the specified packages"),
            ("workspace", "Build all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Build the package’s library"),
            ("bin", "Build the specified binary"),
            ("bins", "Build all binary targets"),
            ("example", "Build the specified example"),
            ("examples", "Build all example targets"),
            ("test", "Build the specified integration test"),
            (
                "tests",
                "Build all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Build the specified benchmark"),
            (
                "benches",
                "Build all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Build all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Build for the given architecture"),
            (
                "release",
                "Build optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("out-dir", "Copy final artifacts to this directory"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            (
                "build-plan",
                "Outputs a series of JSON messages to stdout that indicate the commands to run the build",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "check",
        "Check the current package",
        &[
            ("package", "Check only the specified packages"),
            ("workspace", "Check all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Check the package’s library"),
            ("bin", "Check the specified binary"),
            ("bins", "Check all binary targets"),
            ("example", "Check the specified example"),
            ("examples", "Check all example targets"),
            ("test", "Check the specified integration test"),
            (
                "tests",
                "Check all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Check the specified benchmark"),
            (
                "benches",
                "Check all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Check all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Check for the given architecture"),
            (
                "release",
                "Check optimized artifacts with the release profile",
            ),
            ("profile", "Changes check behavior"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "clean",
        "Remove generated artifacts",
        &[
            ("package", "Clean only the specified packages"),
            (
                "doc",
                "This option will cause cargo clean to remove only the doc directory in the target directory",
            ),
            (
                "release",
                "Clean all artifacts that were built with the release or bench profiles",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("target", "Clean for the given architecture"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "doc",
        "Build a package's documentation",
        &[
            ("open", "Open the docs in a browser after building them"),
            ("no-deps", "Do not build documentation for dependencies"),
            (
                "document-private-items",
                "Include non-public items in the documentation",
            ),
            ("package", "Document only the specified packages"),
            ("workspace", "Document all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Document the package’s library"),
            ("bin", "Document the specified binary"),
            ("bins", "Document all binary targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Document for the given architecture"),
            (
                "release",
                "Document optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "fetch",
        "Fetch dependencies of a package from the network",
        &[
            ("target", "Fetch for the given architecture"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "fix",
        "Automatically fix lint warnings reported by rustc",
        &[
            (
                "broken-code",
                "Fix code even if it already has compiler errors",
            ),
            (
                "edition",
                "Apply changes that will update the code to the latest edition",
            ),
            (
                "edition-idioms",
                "Apply suggestions that will update code to the preferred style for the current edition",
            ),
            ("allow-no-vcs", "Fix code even if a VCS was not detected"),
            (
                "allow-dirty",
                "Fix code even if the working directory has changes",
            ),
            (
                "allow-staged",
                "Fix code even if the working directory has staged changes",
            ),
            ("package", "Fix only the specified packages"),
            ("workspace", "Fix all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Fix the package’s library"),
            ("bin", "Fix the specified binary"),
            ("bins", "Fix all binary targets"),
            ("example", "Fix the specified example"),
            ("examples", "Fix all example targets"),
            ("test", "Fix the specified integration test"),
            (
                "tests",
                "Fix all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Fix the specified benchmark"),
            (
                "benches",
                "Fix all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Fix all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Fix for the given architecture"),
            (
                "release",
                "Fix optimized artifacts with the release profile",
            ),
            ("profile", "Changes fix behavior"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "run",
        "Run the current package",
        &[
            ("package", "The package to run"),
            ("bin", "Run the specified binary"),
            ("example", "Run the specified example"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Run for the given architecture"),
            (
                "release",
                "Run optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "rustc",
        "Compile the current package, and pass extra options to the compiler",
        &[
            ("package", "The package to build"),
            ("lib", "Build the package’s library"),
            ("bin", "Build the specified binary"),
            ("bins", "Build all binary targets"),
            ("example", "Build the specified example"),
            ("examples", "Build all example targets"),
            ("test", "Build the specified integration test"),
            (
                "tests",
                "Build all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Build the specified benchmark"),
            (
                "benches",
                "Build all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Build all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Build for the given architecture"),
            (
                "release",
                "Build optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "rustdoc",
        "Build a package's documentation, using specified custom flags",
        &[
            ("open", "Open the docs in a browser after building them"),
            ("package", "The package to document"),
            ("lib", "Document the package’s library"),
            ("bin", "Document the specified binary"),
            ("bins", "Document all binary targets"),
            ("example", "Document the specified example"),
            ("examples", "Document all example targets"),
            ("test", "Document the specified integration test"),
            (
                "tests",
                "Document all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Document the specified benchmark"),
            (
                "benches",
                "Document all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Document all targets"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Document for the given architecture"),
            (
                "release",
                "Document optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "test",
        "Execute unit and integration tests of a package",
        &[
            ("no-run", "Compile, but don’t run tests"),
            ("no-fail-fast", "Run all tests regardless of failure"),
            ("package", "Test only the specified packages"),
            ("workspace", "Test all members in the workspace"),
            ("all", "Deprecated alias for --workspace"),
            ("exclude", "Exclude the specified packages"),
            ("lib", "Test the package’s library"),
            ("bin", "Test the specified binary"),
            ("bins", "Test all binary targets"),
            ("example", "Test the specified example"),
            ("examples", "Test all example targets"),
            ("test", "Test the specified integration test"),
            (
                "tests",
                "Test all targets in test mode that have the test = true manifest flag set",
            ),
            ("bench", "Test the specified benchmark"),
            (
                "benches",
                "Test all targets in benchmark mode that have the bench = true manifest flag set",
            ),
            ("all-targets", "Test all targets"),
            ("doc", "Test only the library’s documentation"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Test for the given architecture"),
            (
                "release",
                "Test optimized artifacts with the release profile",
            ),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            (
                "message-format",
                "The output format for diagnostic messages",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
            ("jobs", "Number of parallel jobs to run"),
        ],
    ),
    (
        "generate-lockfile",
        "Generate the lockfile for a package",
        &[
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "locate-project",
        "Print a JSON representation of a Cargo.toml file's location",
        &[
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "metadata",
        "Machine-readable metadata about the current package",
        &[
            (
                "no-deps",
                "Output information only about the workspace members and don’t fetch dependencies",
            ),
            (
                "format-version",
                "Specify the version of the output format to use",
            ),
            (
                "filter-platform",
                "This filters the resolve output to only include dependencies for the given target triple",
            ),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "pkgid",
        "Print a fully qualified package specification",
        &[
            (
                "package",
                "Get the package ID for the given package instead of the current package",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "tree",
        "Display a tree visualization of a dependency graph",
        &[
            (
                "invert",
                "Show the reverse dependencies for the given package",
            ),
            ("no-dedupe", "Do not de-duplicate repeated dependencies"),
            (
                "duplicates",
                "Show only dependencies which come in multiple versions (implies --invert)",
            ),
            ("edges", "The dependency kinds to display"),
            (
                "target",
                "Filter dependencies matching the given target-triple",
            ),
            ("charset", "Chooses the character set to use for the tree"),
            ("format", "Set the format string for each package"),
            ("prefix", "Sets how each line is displayed"),
            ("package", "Display only the specified packages"),
            ("workspace", "Display all members in the workspace"),
            ("exclude", "Exclude the specified packages"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
        ],
    ),
    (
        "update",
        "Update dependencies as recorded in the local lock file",
        &[
            ("package", "Update only the specified packages"),
            (
                "aggressive",
                "When used with -p, dependencies of SPEC are forced to update as well",
            ),
            (
                "precise",
                "When used with -p, allows you to specify a specific version number to set the package to",
            ),
            (
                "dry-run",
                "Displays what would be updated, but doesn’t actually write the lockfile",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "vendor",
        "Vendor all dependencies locally",
        &[
            (
                "sync",
                "Specify extra Cargo.toml manifests to workspaces which should also be vendored and synced to the output",
            ),
            (
                "no-delete",
                "Don’t delete the \"vendor\" directory when vendoring, but rather keep all existing contents of the vendor directory",
            ),
            (
                "respect-source-config",
                "Instead of ignoring [source] configuration by default in .cargo/config.toml read it and use it when downloading crates from crates.io, for example",
            ),
            (
                "versioned-dirs",
                "Normally versions are only added to disambiguate multiple versions of the same package",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
        ],
    ),
    (
        "verify-project",
        "Check correctness of crate manifest",
        &[
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("help", "Prints help information"),
        ],
    ),
    (
        "init",
        "Create a new Cargo package in an existing directory",
        &[
            ("bin", "Create a package with a binary target (src/main.rs)"),
            ("lib", "Create a package with a library target (src/lib.rs)"),
            ("edition", "Specify the Rust edition to use"),
            ("name", "Set the package name"),
            (
                "vcs",
                "Initialize a new VCS repository for the given version control system (git, hg, pijul, or fossil) or do not initialize any version control at all (none)",
            ),
            (
                "registry",
                "This sets the publish field in Cargo.toml to the given registry name which will restrict publishing only to that registry",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "install",
        "Build and install a Rust binary",
        &[
            ("vers", "Specify a version to install"),
            ("version", "Specify a version to install"),
            ("git", "Git URL to install the specified crate from"),
            ("branch", "Branch to use when installing from git"),
            ("tag", "Tag to use when installing from git"),
            ("rev", "Specific commit to use when installing from git"),
            ("path", "Filesystem path to local crate to install"),
            ("list", "List all installed packages and their versions"),
            ("force", "Force overwriting existing crates or binaries"),
            (
                "no-track",
                "By default, Cargo keeps track of the installed packages with a metadata file stored in the installation root directory",
            ),
            ("bin", "Install only the specified binary"),
            ("bins", "Install all binaries"),
            ("example", "Install only the specified example"),
            ("examples", "Install all examples"),
            ("root", "Directory to install packages into"),
            ("registry", "Name of the registry to use"),
            ("index", "The URL of the registry index to use"),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("target", "Install for the given architecture"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            (
                "debug",
                "Build with the dev profile instead the release profile",
            ),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("jobs", "Number of parallel jobs to run"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "new",
        "Create a new Cargo package",
        &[
            ("bin", "Create a package with a binary target (src/main.rs)"),
            ("lib", "Create a package with a library target (src/lib.rs)"),
            ("edition", "Specify the Rust edition to use"),
            ("name", "Set the package name"),
            (
                "vcs",
                "Initialize a new VCS repository for the given version control system (git, hg, pijul, or fossil) or do not initialize any version control at all (none)",
            ),
            (
                "registry",
                "This sets the publish field in Cargo.toml to the given registry name which will restrict publishing only to that registry",
            ),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "search",
        "Search packages in crates.io",
        &[
            (
                "limit",
                "Limit the number of results (default: 10, max: 100)",
            ),
            ("index", "The URL of the registry index to use"),
            ("registry", "Name of the registry to use"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "uninstall",
        "Remove a Rust binary",
        &[
            ("package", "Package to uninstall"),
            ("bin", "Only uninstall the binary NAME"),
            ("root", "Directory to uninstall packages from"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "login",
        "Save an API token from the registry locally",
        &[
            ("registry", "Name of the registry to use"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "owner",
        "Manage the owners of a crate on the registry",
        &[
            ("add", "Invite the given user or team as an owner"),
            ("remove", "Remove the given user or team as an owner"),
            ("list", "List owners of a crate"),
            ("token", "API token to use when authenticating"),
            ("index", "The URL of the registry index to use"),
            ("registry", "Name of the registry to use"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "package",
        "Assemble the local package into a distributable tarball",
        &[
            (
                "list",
                "Print files included in a package without making one",
            ),
            ("no-verify", "Don’t verify the contents by building them"),
            (
                "no-metadata",
                "Ignore warnings about a lack of human-usable metadata (such as the description or the license)",
            ),
            (
                "allow-dirty",
                "Allow working directories with uncommitted VCS changes to be packaged",
            ),
            ("target", "Package for the given architecture"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("jobs", "Number of parallel jobs to run"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "publish",
        "Upload a package to the registry",
        &[
            ("dry-run", "Perform all checks without uploading"),
            ("token", "API token to use when authenticating"),
            ("no-verify", "Don’t verify the contents by building them"),
            (
                "allow-dirty",
                "Allow working directories with uncommitted VCS changes to be packaged",
            ),
            ("index", "The URL of the registry index to use"),
            ("registry", "Name of the registry to use"),
            ("target", "Publish for the given architecture"),
            (
                "target-dir",
                "Directory for all generated artifacts and intermediate files",
            ),
            (
                "features",
                "Space or comma separated list of features to activate",
            ),
            (
                "all-features",
                "Activate all available features of all selected packages",
            ),
            (
                "no-default-features",
                "Do not activate the default feature of the current directory’s package",
            ),
            ("manifest-path", "Path to the Cargo.toml file"),
            (
                "frozen",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "locked",
                "Either of these flags requires that the Cargo.lock file is up-to-date",
            ),
            (
                "offline",
                "Prevents Cargo from accessing the network for any reason",
            ),
            ("jobs", "Number of parallel jobs to run"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    (
        "yank",
        "Remove a pushed crate from the index",
        &[
            ("vers", "The version to yank or un-yank"),
            ("undo", "Undo a yank, putting a version back into the index"),
            ("token", "API token to use when authenticating"),
            ("index", "The URL of the registry index to use"),
            ("registry", "Name of the registry to use"),
            ("verbose", "Use verbose output"),
            ("quiet", "No output printed to stdout"),
            ("color", "Control when colored output is used"),
            ("help", "Prints help information"),
        ],
    ),
    ("help", "Get help for a Cargo command", &[]),
    (
        "version",
        "Show version information",
        &[("verbose", "Display additional version information")],
    ),
];
