//! Finding the standard library on disk.
//!
//! A model that says `Oxidelica.Electrical.Analog.Basic.Resistor` needs
//! the library that defines it, and where that lives depends on how the
//! tool was obtained: unpacked from a release archive next to the
//! binary, sitting in a checkout, or pointed at by hand. Both the CLI
//! and the IDE look through the same list of places, so a model behaves
//! the same whichever one opens it.

use std::path::{Path, PathBuf};

/// Environment variable naming the library directory outright.
pub const LIBRARY_VARIABLE: &str = "OXIDELICA_LIB";

/// The variable the language specification names: a list of roots to
/// look through, separated the way the platform separates paths.
pub const MODELICA_PATH: &str = "MODELICAPATH";

/// How deep a library directory is walked. A tree of packages nests as
/// deep as its authors care to nest it, but not without end.
const MAX_TREE_DEPTH: usize = 16;

/// How many levels to climb while looking for a `lib` directory: enough
/// to reach a checkout root from `target/release`.
const CLIMB: usize = 4;

/// The directory holding the library, if one can be found.
///
/// The order is from the most deliberate to the most incidental:
/// `OXIDELICA_LIB`, then a `lib` beside the model being opened or above
/// it, then beside the working directory, then beside the executable -
/// which is where a release archive keeps it.
pub fn library_directory(near: Option<&Path>) -> Option<PathBuf> {
    library_directories(near).into_iter().next()
}

/// Every directory a library may be read from, most deliberate first.
///
/// `MODELICAPATH` may name several, which is what the specification
/// asks of it; the rest of the search contributes at most one.
pub fn library_directories(near: Option<&Path>) -> Vec<PathBuf> {
    fn remember(found: &mut Vec<PathBuf>, path: PathBuf) {
        if holds_models(&path) && !found.contains(&path) {
            found.push(path);
        }
    }
    let mut found: Vec<PathBuf> = Vec::new();
    let asked =
        std::env::var_os(LIBRARY_VARIABLE).is_some() || std::env::var_os(MODELICA_PATH).is_some();
    if let Some(directory) = std::env::var_os(LIBRARY_VARIABLE) {
        remember(&mut found, PathBuf::from(directory));
    }
    if let Some(list) = std::env::var_os(MODELICA_PATH) {
        for root in std::env::split_paths(&list) {
            remember(&mut found, root);
        }
    }
    // A variable that named somewhere settles the matter: mixing what
    // was asked for with what happens to lie around would make a model
    // depend on where it was opened from. It settles it even when what
    // it named holds nothing - that is an empty library, and the
    // answer to it is "nothing", not a search that walks off to
    // whatever is installed. The test was `found.is_empty()`, so a
    // variable naming an empty directory was the same as no variable
    // at all, and a sandbox with nothing in it read the real standard
    // library out of the user's home.
    if !asked {
        if let Some(one) = climbed_library(near) {
            remember(&mut found, one);
        }
        for downloaded in downloaded_libraries() {
            remember(&mut found, downloaded);
        }
    }
    found
}

/// Where `oxidelica library add` puts what it fetches: one directory
/// per library, under the user's data directory. `XDG_DATA_HOME` names
/// it where it is set, which is what a Linux desktop expects; elsewhere
/// it is `~/.local/share`, the same path on every platform so that a
/// library added on one machine is looked for in the same place on the
/// next.
pub fn download_root() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(named) if !named.is_empty() => PathBuf::from(named),
        _ => home()?.join(".local/share"),
    };
    Some(base.join("oxidelica/libraries"))
}

/// The home directory, by the variable each platform names it with.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// The libraries `oxidelica library add` has fetched, by name.
pub fn downloaded_libraries() -> Vec<PathBuf> {
    let Some(root) = download_root() else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found
}

/// The `lib` directory the search finds by looking around, when no
/// variable named one.
fn climbed_library(near: Option<&Path>) -> Option<PathBuf> {
    let model_directory = near.and_then(|path| path.parent().map(PathBuf::from));
    let executable = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from));
    [model_directory, std::env::current_dir().ok(), executable]
        .into_iter()
        .flatten()
        .find_map(|start| climb_for_library(&start))
}

/// Look for `lib` in a directory and in the ones above it.
fn climb_for_library(start: &Path) -> Option<PathBuf> {
    let mut directory = start;
    for _ in 0..=CLIMB {
        let candidate = directory.join("lib");
        if holds_models(&candidate) {
            return Some(candidate);
        }
        directory = directory.parent()?;
    }
    None
}

/// Whether a directory exists and holds at least one Modelica file,
/// at its top or anywhere below it.
fn holds_models(directory: &Path) -> bool {
    !model_files(directory, 0).is_empty()
}

/// Every `.mo` file in a directory tree, in a settled order: a
/// directory's own files before the directories inside it, and each
/// group by name. `package.mo` comes first among its neighbours, since
/// that is where a package says what it is.
fn model_files(directory: &Path, depth: usize) -> Vec<PathBuf> {
    if depth > MAX_TREE_DEPTH {
        return Vec::new();
    }
    let mut here: Vec<PathBuf> = Vec::new();
    let mut below: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(directory).into_iter().flatten().flatten();
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            below.push(path);
        } else if path.extension().is_some_and(|kind| kind == "mo") {
            here.push(path);
        }
    }
    here.sort_by_key(|path| {
        let name = path.file_name().unwrap_or_default().to_owned();
        (name != "package.mo", name)
    });
    below.sort();
    let mut out = here;
    for directory in below {
        out.extend(model_files(&directory, depth + 1));
    }
    out
}

/// Every library file, ready to be passed as context to
/// [`crate::parse_model_with_libraries`]. A library may be one flat
/// directory of `.mo` files or a tree of packages, each file saying
/// with `within` where in the tree it sits. An empty result means no
/// library was found, which is fine for a model that needs none.
pub fn library_sources(near: Option<&Path>) -> Vec<String> {
    library_files(near)
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect()
}

/// Every Modelica file of one directory tree, in the same order.
pub fn library_files_in(directory: &Path) -> Vec<PathBuf> {
    model_files(directory, 0)
}

/// The files [`library_sources`] reads, in the order it reads them.
/// What a name is worth knowing for is saying which file a complaint
/// about a library came from.
pub fn library_files(near: Option<&Path>) -> Vec<PathBuf> {
    library_directories(near)
        .iter()
        .flat_map(|directory| model_files(directory, 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that touch the environment take turns.
    static ENVIRONMENT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Every variable this module reads or writes, held as one list
    /// rather than named test by test, so that a test cannot forget
    /// the one it happens to disturb.
    const HELD: [&str; 5] = [
        LIBRARY_VARIABLE,
        MODELICA_PATH,
        "XDG_DATA_HOME",
        "HOME",
        "USERPROFILE",
    ];

    /// A turn at the process environment, given back when the turn
    /// ends.
    ///
    /// The environment belongs to the process and not to a test, so a
    /// test that leaves it changed changes what its neighbours
    /// measure - and the lock above recovers from poison on purpose,
    /// which means the suite deliberately carries on into the next
    /// test after one has panicked. The putting back used to be
    /// written at the end of each test by hand, and it was wrong three
    /// ways at once: `XDG_DATA_HOME` was removed and never put back at
    /// all, the helper that points it at a sandbox left it pointing at
    /// a directory the sandbox then deleted, and two tests put their
    /// variables back only after asserting, so a failure left them
    /// changed for everything that ran afterwards. Here the values are
    /// read before the test touches anything and written back when the
    /// guard drops, which happens on the way out of a panic as well.
    ///
    /// The values are restored before the lock is released, which is
    /// what the field order says: this `drop` runs first, the fields
    /// after it, in the order they are declared.
    struct EnvironmentTurn {
        held: Vec<(&'static str, Option<std::ffi::OsString>)>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Drop for EnvironmentTurn {
        fn drop(&mut self) {
            for (name, value) in &self.held {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    fn environment_turn() -> EnvironmentTurn {
        let _lock = ENVIRONMENT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        EnvironmentTurn {
            held: HELD
                .iter()
                .map(|name| (*name, std::env::var_os(name)))
                .collect(),
            _lock,
        }
    }

    /// Keep a test's search to what the test made: a data directory
    /// with nothing in it means no fetched library joins the answer.
    fn without_fetched_libraries(root: &Path) {
        std::env::set_var("XDG_DATA_HOME", root.join("no-libraries"));
    }

    /// A throwaway tree with a library in it.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Sandbox {
            let root = std::env::temp_dir().join(format!(
                "oxidelica-lib-{}-{name}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("lib")).unwrap();
            std::fs::create_dir_all(root.join("deep/nested")).unwrap();
            std::fs::write(root.join("lib/Tiny.mo"), "package Tiny end Tiny;").unwrap();
            std::fs::write(root.join("lib/notes.txt"), "not a model").unwrap();
            Sandbox(root)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A library read from a directory nobody installed keeps its own
    /// resources.
    ///
    /// `modelica://Modelica/Resources/x.txt` means a file of the
    /// library the model belongs to. Looked for under the installed
    /// copy instead, it is found on a machine that has one and missing
    /// on a machine that does not - which is the difference between a
    /// desk and a build machine, and the reason the library check
    /// counted twenty-one fewer models there than here.
    #[test]
    fn a_turn_at_the_environment_is_given_back_through_a_panic() {
        // What a failing test used to cost: not one red mark but
        // several, because the environment it had changed was still
        // changed for everything that ran after it. The lock recovers
        // from poison on purpose, so there is nothing else stopping
        // the next test from running in the leftovers.
        // Both readings are taken under a turn of their own, and that
        // is the whole of what this test got wrong the first time. A
        // reading taken outside the lock is not a reading of the
        // environment but of whoever holds it just then: another test
        // in the middle of its own turn has the variables dirty by
        // design, and puts them back only when the turn ends. Run
        // 48818241162 caught it on the build machine with
        // `oxidelica-lib-3430-tree-ThreadId(79)/no-libraries` in
        // XDG_DATA_HOME - a value none of the three lines below ever
        // writes and only `a_library_may_be_a_tree_of_packages` does.
        // The turn had put the environment back; the reading was of
        // somebody else's. Under the lock there is no such moment,
        // because every turn restores before it releases.
        let reading = || -> Vec<Option<std::ffi::OsString>> {
            let _turn = environment_turn();
            HELD.iter().map(std::env::var_os).collect()
        };
        let before = reading();
        // Putting back has two halves - a value that was there, and
        // an absence that was there - and this says the second half is
        // actually exercised below rather than assumed to be. Nothing
        // outside these tests sets the library variable, and every one
        // of them now gives it back, so it is absent here.
        assert!(
            before[0].is_none(),
            "{} was already set, so this test cannot watch an absence \
             being put back",
            HELD[0]
        );
        let fell = std::panic::catch_unwind(|| {
            let _turn = environment_turn();
            std::env::set_var("XDG_DATA_HOME", "/nowhere-in-particular");
            std::env::set_var(LIBRARY_VARIABLE, "/nor-here");
            std::env::remove_var("HOME");
            std::env::remove_var("USERPROFILE");
            panic!("as a failing test does");
        });
        assert!(fell.is_err(), "the closure was supposed to fall over");
        // Taking a turn here says something the first draft of this
        // test could not: that the lock the closure poisoned can still
        // be had, which is what lets everything after it run.
        let after = reading();
        assert_eq!(after, before, "the turn did not put the environment back");
    }

    #[test]
    fn a_resource_is_read_from_the_library_that_was_named() {
        let _turn = environment_turn();
        let sandbox = Sandbox::new("resource");
        without_fetched_libraries(&sandbox.0);
        // A library called Modelica, in a directory called something
        // else, with a file of its own beside it.
        let held = sandbox.0.join("checkout");
        std::fs::create_dir_all(held.join("Modelica/Resources/Data")).unwrap();
        std::fs::write(
            held.join("Modelica/package.mo"),
            "package Modelica end Modelica;",
        )
        .unwrap();
        std::fs::write(held.join("Modelica/Resources/Data/rows.txt"), "#1\n").unwrap();
        std::env::set_var(LIBRARY_VARIABLE, &held);
        let found = library_directories(None);
        assert_eq!(
            found,
            vec![held.clone()],
            "the directory that was named is where a library is read from"
        );
        // An installed library of the same name, holding no resources:
        // this is the machine the check has to survive. With the
        // installed copy answering first, the resource of the library
        // actually being read is invisible - which is what made the
        // same tree measure twenty-one models apart on a build machine
        // and on a desk.
        let installed = sandbox.0.join("installed");
        std::fs::create_dir_all(installed.join("Modelica")).unwrap();
        std::fs::write(
            installed.join("Modelica/package.mo"),
            "package Modelica end Modelica;",
        )
        .unwrap();
        // MODELICAPATH names the installed copy first, the way a
        // machine with a library installed has it. The check sets
        // OXIDELICA_LIB to the directory it was pointed at, and that
        // is the more deliberate of the two: what was asked for wins
        // over what happens to lie around.
        std::env::set_var("MODELICAPATH", &installed);
        // And the URI reaches the file under the library that was
        // named, not under the installed one.
        let found =
            crate::flatten::resource_for_test("modelica://Modelica/Resources/Data/rows.txt");
        std::env::remove_var(LIBRARY_VARIABLE);
        std::env::remove_var("MODELICAPATH");
        let found = found.expect("the resource belongs to the library that was named");
        assert!(
            found.starts_with(&held.to_string_lossy().into_owned()),
            "read from somewhere else entirely: {found}"
        );
    }

    #[test]
    fn with_no_home_there_is_nowhere_to_keep_a_library() {
        let _turn = environment_turn();
        std::env::remove_var("XDG_DATA_HOME");
        std::env::remove_var("HOME");
        std::env::remove_var("USERPROFILE");
        assert!(download_root().is_none());
        assert!(downloaded_libraries().is_empty());
    }

    #[test]
    fn a_library_is_found_above_the_model() {
        let _turn = environment_turn();
        let sandbox = Sandbox::new("above");
        without_fetched_libraries(&sandbox.0);
        let model = sandbox.0.join("deep/nested/model.mo");
        let found = library_directory(Some(&model)).expect("found by climbing");
        assert_eq!(
            found.canonicalize().unwrap(),
            sandbox.0.join("lib").canonicalize().unwrap()
        );
        // And its contents come back, text files left out.
        let sources = library_sources(Some(&model));
        assert_eq!(sources.len(), 1);
        assert!(sources[0].contains("package Tiny"));
    }

    #[test]
    fn a_library_may_be_a_tree_of_packages() {
        let _turn = environment_turn();
        let sandbox = Sandbox::new("tree");
        without_fetched_libraries(&sandbox.0);
        let root = sandbox.0.join("lib");
        std::fs::create_dir_all(root.join("Demo/Electrical")).unwrap();
        std::fs::write(
            root.join("Demo/package.mo"),
            "package Demo constant Real pi = 3.141592653589793; end Demo;",
        )
        .unwrap();
        std::fs::write(
            root.join("Demo/Electrical/package.mo"),
            "within Demo; package Electrical end Electrical;",
        )
        .unwrap();
        std::fs::write(
            root.join("Demo/Electrical/Lamp.mo"),
            "within Demo.Electrical; model Lamp parameter Real watts = 60; \
             Real energy(start = 0); equation der(energy) = watts; end Lamp;",
        )
        .unwrap();

        // Every file below the library directory is picked up, and a
        // package says what it is before its members are read.
        let model = sandbox.0.join("use.mo");
        let sources = library_sources(Some(&model));
        assert_eq!(sources.len(), 4, "one per file, `Tiny.mo` included");
        let demo = sources
            .iter()
            .position(|s| s.contains("package Demo"))
            .unwrap();
        let lamp = sources
            .iter()
            .position(|s| s.contains("model Lamp"))
            .unwrap();
        assert!(demo < lamp, "a package comes before what is inside it");

        // And the names those files declare are the ones a model uses.
        let flat = crate::parse_model_with_libraries(
            &sources,
            "model M Demo.Electrical.Lamp lamp(watts = 100); Real turn; \
             equation turn = Demo.pi; end M;",
        )
        .unwrap();
        assert!(flat.components.iter().any(|c| c.name == "lamp.energy"));
        assert_eq!(
            flat.components
                .iter()
                .find(|c| c.name == "lamp.watts")
                .unwrap()
                .binding,
            Some(crate::ast::Expr::Number(100.0))
        );
    }

    #[test]
    fn the_library_variable_names_one_outright() {
        let _turn = environment_turn();
        let sandbox = Sandbox::new("named");
        std::env::set_var(LIBRARY_VARIABLE, sandbox.0.join("lib"));
        let found = library_directories(None);
        let sources = library_sources(None);
        std::env::remove_var(LIBRARY_VARIABLE);
        assert_eq!(
            found[0].canonicalize().unwrap(),
            sandbox.0.join("lib").canonicalize().unwrap()
        );
        assert_eq!(sources.len(), 1);

        // A variable naming somewhere with no models in it names an
        // empty library, and the answer to that is nothing. It used to
        // be no help - the search went on to whatever was installed -
        // and that is how a sandbox with nothing in it came to read
        // the real standard library out of the user's home, four
        // thousand models deep, in a test that meant to read none.
        std::env::set_var(LIBRARY_VARIABLE, sandbox.0.join("deep"));
        let found = library_directories(Some(&sandbox.0.join("deep/nested/model.mo")));
        std::env::remove_var(LIBRARY_VARIABLE);
        assert!(
            found.is_empty(),
            "a variable naming an empty directory settles the matter: {found:?}"
        );
    }

    #[test]
    fn modelicapath_names_the_roots() {
        let _turn = environment_turn();
        let first = Sandbox::new("path-one");
        let second = Sandbox::new("path-two");
        std::fs::write(second.0.join("lib/Other.mo"), "package Other end Other;").unwrap();
        let list = std::env::join_paths([first.0.join("lib"), second.0.join("lib")]).unwrap();
        std::env::set_var(MODELICA_PATH, &list);
        let found = library_directories(None);
        std::env::remove_var(MODELICA_PATH);
        assert!(found.len() >= 2, "{found:?}");
        assert_eq!(
            found[0].canonicalize().unwrap(),
            first.0.join("lib").canonicalize().unwrap()
        );
        assert_eq!(
            found[1].canonicalize().unwrap(),
            second.0.join("lib").canonicalize().unwrap()
        );
    }

    #[test]
    fn a_directory_without_models_is_not_a_library() {
        let _turn = environment_turn();
        let sandbox = Sandbox::new("empty");
        let bare = sandbox.0.join("deep");
        std::fs::create_dir_all(bare.join("lib")).unwrap();
        // `deep/lib` exists but holds nothing, so the search keeps going
        // up and lands on the real one.
        let model = bare.join("nested/model.mo");
        let found = library_directory(Some(&model)).expect("keeps climbing");
        assert_eq!(
            found.canonicalize().unwrap(),
            sandbox.0.join("lib").canonicalize().unwrap()
        );
        assert!(!holds_models(&bare.join("lib")));
    }
}
