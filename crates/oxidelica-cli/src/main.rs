//! M0 spike CLI: `oxidelica simulate model.mo [--stop T] [--dt H] [-o out.csv]`
//! and `oxidelica parse model.mo` to dump the compiled model structure.

use oxidelica_parser::{Variability, WhenAction};
use oxidelica_sim::compile;
use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "Oxidelica M0 - a Modelica subset simulator

Usage:
  oxidelica simulate <file.mo> [--stop T] [--dt H] [--solver NAME] [--tolerance X]
                            [-o result.csv]
                            solvers: auto (default), dopri45, bdf (stiff), rk4
                            --tolerance overrides the model's experiment annotation
  oxidelica parse <file.mo>
  oxidelica why <file.mo|Library.Class> <variable>
                            where a variable's value comes from
  oxidelica library list
  oxidelica library add <name|git-url> [--version TAG] [--as NAME]
                            names: modelica (the Modelica Standard Library)
  oxidelica library check [<directory>] [--list] [--refused] [--only <Class>]
                            [--slow N]  the N dearest models, by half
                            [--without <file>] every model but those named
                            [--only-from <file>] only the models named
                            [--with-heavy] the carved-out giants too
                            [--models] name the models it would read, and stop

The standard library is looked for as `lib` next to the model, next to
the working directory or next to the binary, and among the libraries
`library add` has fetched; OXIDELICA_LIB names one outright and
MODELICAPATH names a list.

`library check` reads the models at once, on seven cores in ten, so
that the machine stays usable while the check runs. OXIDELICA_THREADS
says how many threads to use instead.";

/// Where the Modelica Standard Library is fetched from, and the release
/// fetched when none is asked for.
const MSL_REPOSITORY: &str = "https://github.com/modelica/ModelicaStandardLibrary.git";
const MSL_VERSION: &str = "v4.1.0";

/// Dispatch the command line to a subcommand.
fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str);

    // Asked for anywhere on the line, help is answered before anything
    // runs. Without this `library check --help` fell through to a check
    // of the whole library, and one such run left on a desk spent two
    // hours of processor time and fifteen gigabytes before it was found.
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return Ok(());
    }

    match command {
        Some("simulate") => simulate(&args[1..]),
        Some("parse") => parse(&args[1..]),
        Some("why") => why(&args[1..]),
        Some("library") => library(&args[1..]),
        _ => Err(USAGE.to_string()),
    }
}

/// Read and parse a model file in the context of the libraries, which
/// are looked for near the model itself as well as near the binary - a
/// model does not have to sit in the project to use them.
fn load(path: &str) -> Result<oxidelica_parser::Model, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let libraries = oxidelica_parser::library_sources(Some(std::path::Path::new(path)));
    // Where somebody asked to see where each name went: a refusal
    // that names a class of the base rather than of the medium at
    // hand is the whole of the media question, and the trail is what
    // says which of the two a name landed on.
    let _trail = std::env::var("OXIDELICA_NAME_TRAIL")
        .is_ok()
        .then(oxidelica_parser::Trail::kept);
    let read = oxidelica_parser::parse_model_with_libraries(&libraries, &source);
    if std::env::var("OXIDELICA_NAME_COUNTS").is_ok() {
        let (asked, walked) = oxidelica_parser::name_counts();
        eprintln!("names: {asked} asked, {walked} walked out");
    }
    read.map_err(|e| format!("{path}: {e}"))
}

/// Read a model named either as a file or as a class of the libraries.
///
/// Asking about a standard-library model otherwise means writing a
/// file whose only purpose is to name it, and the question is usually
/// asked about a library model: that is where the models that will not
/// run are. A name with a path separator or a `.mo` suffix is a file,
/// and anything else is looked up among the classes.
fn load_named(what: &str) -> Result<oxidelica_parser::Model, String> {
    let looks_like_a_file = what.ends_with(".mo")
        || what.contains('/')
        || what.contains('\\')
        || std::path::Path::new(what).exists();
    if looks_like_a_file {
        return load(what);
    }
    let files = oxidelica_parser::library_files(None);
    if files.is_empty() {
        return Err(format!(
            "no libraries to look for {what} in, and it is not a file"
        ));
    }
    let mut classes = Vec::new();
    for file in &files {
        let Ok(source) = std::fs::read_to_string(file) else {
            continue;
        };
        if let Ok(mut found) = oxidelica_parser::parse_file(&source) {
            classes.append(&mut found);
        }
    }
    if !classes.iter().any(|c| c.name == what) {
        return Err(format!("no class called {what} in the libraries"));
    }
    oxidelica_parser::flatten_named(&classes, what)
}

/// `why` subcommand: where a variable's value comes from.
///
/// Debugging a model that will not run means asking the same question
/// over and over: this variable has no value, or the wrong one, so who
/// was supposed to give it one? Answering it by reading the flat model
/// by hand is slow, because the flat model is thousands of lines and
/// the variable is mentioned in a dozen of them. This gathers the
/// dozen: what the variable was declared as, what its declaration
/// bound, and every equation that names it, on either side.
///
/// The model is taken as a file or as a class of the libraries, so a
/// standard-library model can be asked about without writing a file
/// that instantiates it.
fn why(args: &[String]) -> Result<(), String> {
    let what = args.first().ok_or(USAGE)?;
    let wanted = args.get(1).ok_or(USAGE)?;
    let model = load_named(what)?;

    println!("in {}, about `{wanted}`:", model.name);

    // Everything whose name is the one asked for, or which lives
    // inside it: asking about a record or a component is asking about
    // the fields underneath, and nobody wants to ask again for each.
    let named: Vec<&oxidelica_parser::Component> = model
        .components
        .iter()
        .filter(|c| c.name == *wanted || c.name.starts_with(&format!("{wanted}.")))
        .collect();

    if named.is_empty() {
        println!("  declared: nowhere - no component of the flat model is called that");
    }
    for component in &named {
        let variability = match component.variability {
            Variability::Parameter => "parameter ",
            Variability::Constant => "constant ",
            Variability::Discrete => "discrete ",
            Variability::Continuous => "",
        };
        println!(
            "  declared: {variability}{} {}",
            component.type_name, component.name
        );
        match &component.binding {
            Some(expr) => println!("    bound to: {}", expr.describe()),
            None => println!("    bound to: nothing"),
        }
        if let Some(expr) = &component.start {
            println!("    start: {}", expr.describe());
        }
        if let Some(expr) = &component.min {
            println!("    min: {}", expr.describe());
        }
        if let Some(expr) = &component.max {
            println!("    max: {}", expr.describe());
        }
        if let Some(fixed) = component.fixed {
            println!("    fixed: {fixed}");
        }
        if let Some(unit) = &component.unit {
            println!("    unit: {unit}");
        }
        // Where the declaration came from is the question behind the
        // question: a value that went missing went missing in some
        // class, and the flat name says which.
        if let Some((instance, _)) = component.name.rsplit_once('.') {
            println!("    inside: {instance}");
        }
    }

    let mentions = |side: &oxidelica_parser::Expr| {
        let mut found = false;
        side.for_each(&mut |part| {
            if let oxidelica_parser::Expr::Ref(name) = part {
                if name == wanted || name.starts_with(&format!("{wanted}.")) {
                    found = true;
                }
            }
        });
        found
    };

    let mut said = 0usize;

    // A name is used by a binding as much as by an equation, and a
    // parameter of a record is used by nothing else: `resistor.R =
    // cellData.rcData.R` is a declaration's binding, not an equation
    // of the flat model. Read only the equations, the instrument
    // answers "named by no equation" about a name the compiler is at
    // that moment complaining it cannot evaluate - which reads as
    // "this name does not exist" and sends the reader looking for a
    // flattening fault that is not there.
    for component in &model.components {
        let Some(expr) = &component.binding else {
            continue;
        };
        if !mentions(expr) {
            continue;
        }
        said += 1;
        println!("  binding: {} = {}", component.name, expr.describe());
    }

    for (what, equations) in [
        ("equation", &model.equations),
        ("initial equation", &model.initial_equations),
    ] {
        for item in equations.iter() {
            if !mentions(&item.lhs) && !mentions(&item.rhs) {
                continue;
            }
            said += 1;
            println!(
                "  {what}: {} = {}",
                item.lhs.describe(),
                item.rhs.describe()
            );
            if !item.origin.is_empty() {
                println!("    written in: {}", item.origin);
            }
        }
    }

    // A `when` is where a discrete variable gets its value, and a
    // discrete variable with no `when` is the usual reason one is
    // stuck at zero, so their absence is worth as much as their
    // presence.
    for clause in &model.when_clauses {
        for branch in &clause.branches {
            for action in &branch.actions {
                let (target, value) = match action {
                    WhenAction::Assign(name, value) => (name.clone(), value.describe()),
                    WhenAction::Reinit(name, value) => {
                        (name.clone(), format!("reinit to {}", value.describe()))
                    }
                    _ => continue,
                };
                if target != *wanted && !target.starts_with(&format!("{wanted}.")) {
                    continue;
                }
                said += 1;
                println!("  when {}: {target} = {value}", branch.condition.describe());
            }
        }
    }

    if said == 0 {
        println!("  named by: no equation of the flat model");
    }

    // What the compiler made of it, when it got that far. A variable
    // that flattened and still has no value is a different problem
    // from one that never reached the compiler, and the two look the
    // same until this is asked.
    match compile(&model) {
        Ok(compiled) => {
            let value = compiled
                .parameters
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| *value);
            match value {
                Some(value) => println!("  settled as: a parameter worth {value}"),
                None if compiled.states.iter().any(|name| name == wanted) => {
                    println!("  settled as: a state of the run")
                }
                None if compiled.algebraics.iter().any(|name| name == wanted) => {
                    println!("  settled as: an algebraic variable of the run")
                }
                None => println!("  settled as: nothing the compiled model names"),
            }
        }
        Err(refusal) => println!("  the compiler refused the model: {refusal}"),
    }
    Ok(())
}

/// `parse` subcommand: print the compiled model structure.
fn parse(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or(USAGE)?;
    let model = load(path)?;
    let compiled = compile(&model).map_err(|e| e.to_string())?;

    println!("model {}", compiled.name);
    if let Some(desc) = &model.description {
        println!("  \"{desc}\"");
    }
    println!("  parameters:");
    for (name, value) in &compiled.parameters {
        println!("    {name} = {value}");
    }
    println!("  states ({}):", compiled.states.len());
    for (name, init) in compiled.states.iter().zip(&compiled.initial) {
        println!("    {name}(start = {init})");
    }
    println!("  algebraic ({}):", compiled.algebraics.len());
    for name in &compiled.algebraics {
        println!("    {name}");
    }
    println!(
        "  jacobian: {} evaluation(s) per refresh for {} state(s)",
        compiled.jacobian_cost(),
        compiled.states.len()
    );
    println!("  evaluation plan:");
    for line in compiled.plan_summary() {
        println!("    {line}");
    }
    println!(
        "  experiment: stop = {}, step = {}",
        compiled.stop_time, compiled.step
    );
    Ok(())
}

/// `simulate` subcommand: run the model and emit CSV.
fn simulate(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or(USAGE)?;
    let mut stop: Option<f64> = None;
    let mut dt: Option<f64> = None;
    let mut out: Option<String> = None;
    let mut solver: Option<oxidelica_sim::SolverMethod> = None;
    let mut tolerance: Option<f64> = None;

    let mut i = 1;
    while i < args.len() {
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{} requires a value", args[*i - 1]))
        };
        match args[i].as_str() {
            "--stop" => {
                stop = Some(
                    take_value(&mut i)?
                        .parse()
                        .map_err(|e| format!("--stop: {e}"))?,
                )
            }
            "--dt" => {
                dt = Some(
                    take_value(&mut i)?
                        .parse()
                        .map_err(|e| format!("--dt: {e}"))?,
                )
            }
            "--solver" => {
                let name = take_value(&mut i)?;
                solver = Some(
                    oxidelica_sim::SolverMethod::from_name(&name)
                        .ok_or_else(|| format!("unknown solver `{name}`"))?,
                );
            }
            "--tolerance" => {
                let value: f64 = take_value(&mut i)?
                    .parse()
                    .map_err(|e| format!("--tolerance: {e}"))?;
                // A tolerance of zero or below asks the step control for
                // the impossible, and NaN for nothing at all.
                if !(value > 0.0 && value.is_finite()) {
                    return Err(format!("--tolerance: {value} is not a positive number"));
                }
                tolerance = Some(value);
            }
            "-o" | "--out" => out = Some(take_value(&mut i)?),
            other => return Err(format!("unknown flag `{other}`\n\n{USAGE}")),
        }
        i += 1;
    }

    // A class of the libraries as well as a file: a wrapper file
    // `model W extends M; end W;` loses `M`'s experiment annotation, and
    // the stop time a comparison of solvers must run to is that one.
    let model = load_named(path)?;
    let mut compiled = compile(&model).map_err(|e| e.to_string())?;
    if let Some(t) = stop {
        compiled.stop_time = t;
    }
    if let Some(h) = dt {
        compiled.step = h;
    }
    if let Some(method) = solver {
        compiled.method = method;
    }
    // The command line beats the model's own experiment annotation: a
    // model run against itself at a finer tolerance is the comparison
    // that shows an answer depending on the size of the step.
    if let Some(t) = tolerance {
        compiled.tolerance = t;
    }

    let started = std::time::Instant::now();
    let result = compiled.simulate().map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();

    match out {
        Some(file) => {
            std::fs::write(&file, result.to_csv())
                .map_err(|e| format!("cannot write {file}: {e}"))?;
            println!(
                "{}: {} steps in {:.1?} ({}) -> {}",
                compiled.name,
                result.rows.len() - 1,
                elapsed,
                result.method.name(),
                file
            );
        }
        None => print!("{}", result.to_csv()),
    }

    if let Some(message) = &result.terminated {
        eprintln!("{message}");
    }
    // A short final-point summary on stderr so it does not mix with CSV
    // on stdout.
    if let Some(last) = result.rows.last() {
        let summary: Vec<String> = result
            .columns
            .iter()
            .zip(last)
            .map(|(name, value)| format!("{name} = {value:.6}"))
            .collect();
        eprintln!("final point: {}", summary.join(", "));
    }
    // The events that changed something, a whole number that two
    // solvers agreeing on a model agree on exactly: the sharpest half of
    // comparing them, since a lost crossing is a missing unit here.
    eprintln!("events: {}", result.events);
    eprintln!("tolerance: {:e}", compiled.tolerance);
    let [relations, on_time, samples, whens] = compiled.event_sources();
    eprintln!(
        "event sources: {relations} relations, {on_time} on time, {samples} samples, {whens} when"
    );
    Ok(())
}

/// `library` subcommand: fetch a library, say which are here, or
/// measure how much of one this compiler can read.
fn library(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => library_list(),
        Some("add") => library_add(&args[1..]),
        Some("check") => library_check(&args[1..]),
        _ => Err(USAGE.to_string()),
    }
}

/// The libraries in view, and where each was found.
fn library_list() -> Result<(), String> {
    let directories = oxidelica_parser::library_directories(None);
    if directories.is_empty() {
        println!("no libraries in view");
        if let Some(root) = oxidelica_parser::download_root() {
            println!(
                "`oxidelica library add modelica` would put one in {}",
                root.display()
            );
        }
        return Ok(());
    }
    for directory in directories {
        let files = oxidelica_parser::library_files_in(&directory);
        println!("{} ({} file(s))", directory.display(), files.len());
    }
    Ok(())
}

/// `library add <name|url> [--version TAG] [--as NAME]`: clone a
/// library into the place the search already looks.
///
/// The fetching is `git clone --depth 1`, run as a command rather than
/// spoken over HTTP from here: a library is a git repository, `git`
/// checks what it downloads against the tag it was asked for, and this
/// compiler stays free of a network stack of its own.
fn library_add(args: &[String]) -> Result<(), String> {
    let what = args.first().ok_or(USAGE)?;
    let (mut url, mut name, mut version) = match what.as_str() {
        "modelica" | "msl" => (
            MSL_REPOSITORY.to_string(),
            "Modelica".to_string(),
            MSL_VERSION.to_string(),
        ),
        url => (url.to_string(), name_of_repository(url), "main".to_string()),
    };
    let mut i = 1;
    while i < args.len() {
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{} requires a value", args[*i - 1]))
        };
        match args[i].as_str() {
            "--version" => version = value(&mut i)?,
            "--as" => name = value(&mut i)?,
            "--from" => url = value(&mut i)?,
            other => return Err(format!("unknown flag `{other}`\n\n{USAGE}")),
        }
        i += 1;
    }
    let root = oxidelica_parser::download_root()
        .ok_or("no home directory to keep libraries in; set MODELICAPATH instead")?;
    let target = root.join(&name);
    if target.exists() {
        return Err(format!(
            "{} is already there; remove it to fetch again",
            target.display()
        ));
    }
    std::fs::create_dir_all(&root).map_err(|e| format!("cannot make {}: {e}", root.display()))?;
    println!("fetching {url} at {version} into {}", target.display());
    let status = std::process::Command::new("git")
        .args(["clone", "--depth", "1", "--branch", &version, &url])
        .arg(&target)
        .status()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !status.success() {
        return Err(format!("git could not fetch {url} at {version}"));
    }
    println!("{name} is in {}", target.display());
    Ok(())
}

/// The last part of a repository URL, without the `.git`.
fn name_of_repository(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("library")
        .trim_end_matches(".git")
        .to_string()
}

/// `library check [<directory>] [--list] [--only <Class>]`: read every file of a library
/// and every model in it, and say how far each got. What it prints is a
/// count and the reasons that came up most, so that the distance
/// between this compiler and a library is a number rather than an
/// impression. `--list` names the models that flatten, which is what
/// tells a step forward from a step sideways; `--refused` names each
/// model that did not, with what stopped it, which is what tells how
/// many barriers stand behind one another.
/// The models carved out of the main check into a scheduled run of
/// their own, where the list lives.
const HEAVY_MODELS: &str = "scripts/heavy_models.txt";

/// The models whose Jacobians are counted apart, where the list lives.
///
/// The two solenoids of `FluxTubes` build 124 Jacobians at one
/// difference step, 2812 at another and none at a third: their count
/// says which step the run happened to take, not what the solver costs.
/// Summed with the rest they own a band of five percent, so they are
/// still run and still counted, on a line of their own.
const LOOSE_JACOBIANS: &str = "scripts/loose_jacobians.txt";

/// The models one file names, or a refusal.
///
/// A file that is not there is a failure and not an empty set. Read as
/// empty, `--without` would quietly measure everything and
/// `--only-from` would measure nothing and hold its floors against it,
/// which is the shape of the zero this project has already been bitten
/// by.
fn named_in_file(path: &str) -> Result<Option<HashSet<String>>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|why| format!("cannot read the list of models `{path}`: {why}"))?;
    let names: HashSet<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect();
    if names.is_empty() {
        return Err(format!("the list of models `{path}` names none"));
    }
    Ok(Some(names))
}

fn library_check(args: &[String]) -> Result<(), String> {
    let list = args.iter().any(|arg| arg == "--list");
    // One model rather than the library. Asking what became of a
    // single name used to mean running all thousand-odd of them, six
    // minutes for one line - so the answer to "did this model
    // survive" came at the price of a full corpus run, four times
    // over in a bad shift.
    let only = args
        .iter()
        .position(|arg| arg == "--only")
        .and_then(|at| args.get(at + 1))
        .cloned();
    let refused_each = args.iter().any(|arg| arg == "--refused");
    // A named set of models, taken out of the check or made the whole
    // of it. Three models of `Spice3` cost seventy-two percent of the
    // run half between them, and what they measure is the speed of the
    // solver rather than how much of the library reads - so they run on
    // a schedule of their own, against floors of their own. One list
    // serves both halves of that arrangement: the main check passes it
    // to `--without`, the scheduled one to `--only-from`, and neither
    // can drift from the other because there is only one file.
    //
    // A flag may be given more than once, and then the sets are taken
    // together: the main pass of the library job leaves out both the
    // carved-out giants and the dear models the second pass reads, and
    // a flag read only where it first stood would quietly have kept the
    // second list in.
    let named_in = |flag: &str| -> Result<Option<HashSet<String>>, String> {
        let mut together: Option<HashSet<String>> = None;
        for (at, arg) in args.iter().enumerate() {
            if arg != flag {
                continue;
            }
            let Some(path) = args.get(at + 1) else {
                continue;
            };
            if let Some(names) = named_in_file(path)? {
                together.get_or_insert_with(HashSet::new).extend(names);
            }
        }
        Ok(together)
    };
    let without = named_in("--without")?;
    let only_from = named_in("--only-from")?;
    // A key that can be forgotten belongs in the default. The carved
    // out set was carved out precisely so that nobody waits eleven
    // minutes on three giants, and a bare `library check` waited for
    // them anyway because the scripts passed `--without` and the hand
    // at the terminal did not. So the main pass excludes that set of
    // its own accord, where the file is visible from the working
    // directory; `--with-heavy` asks for them back, and `--only-from`
    // is untouched, since a run whose whole point is the giants may
    // not have them taken away.
    let with_heavy = args.iter().any(|arg| arg == "--with-heavy");
    let without = match (
        &without,
        &only_from,
        with_heavy,
        std::path::Path::new(HEAVY_MODELS).is_file(),
    ) {
        (None, None, false, true) => named_in_file(HEAVY_MODELS)?,
        // Run from anywhere but the root of the tree, the set is not
        // in sight and the check measures every model, giants and all.
        // That is still the reading - the scripts and the hand count
        // the same thing - but it used to happen without a word, and a
        // pair taken from `/tmp` counted 1043 where the root counts
        // 1020 with nobody told why. So it is said, every time.
        (None, None, false, false) => {
            eprintln!(
                "warning: the carved-out set `{HEAVY_MODELS}` is not visible from {}, \
                 so it is NOT left out: this check measures the heavy models too \
                 (run from the root of the tree, or pass --without or --with-heavy)",
                std::env::current_dir()
                    .map(|dir| format!("`{}`", dir.display()))
                    .unwrap_or_else(|_| "the working directory".to_string())
            );
            without
        }
        _ => without,
    };
    // Read the way the carved-out set is, from where the check is run,
    // so the scripts and a hand at the terminal count the same thing.
    let loose = if std::path::Path::new(LOOSE_JACOBIANS).is_file() {
        named_in_file(LOOSE_JACOBIANS)?.unwrap_or_default()
    } else {
        HashSet::new()
    };
    // The dearest models by name, both halves apart. A time per model
    // says the compiler got slower; it does not say where, and a
    // hunt for the where used to mean two binaries and two runs of
    // the corpus. `--slow N` answers it from the run already being
    // made: the N models that cost the most flattening, and the N
    // that cost the most running, each with its seconds.
    let slow: usize = args
        .iter()
        .position(|arg| arg == "--slow")
        .and_then(|at| args.get(at + 1))
        .and_then(|given| given.parse().ok())
        .unwrap_or(0);
    // The directory is the argument that is neither a flag nor a
    // flag's value. Written as "the first thing without dashes" it
    // read `--slow 20` as a library called `20` whenever the flag
    // came first, and answered about no library at all.
    let directory = args
        .iter()
        .enumerate()
        .find(|(at, arg)| {
            !arg.starts_with("--")
                && !matches!(
                    at.checked_sub(1).and_then(|before| args.get(before)),
                    Some(flag) if flag == "--only"
                        || flag == "--slow"
                        || flag == "--without"
                        || flag == "--only-from"
                )
        })
        .map(|(_, arg)| arg);
    let files = match directory {
        Some(path) => {
            // A library is checked where it was named, and its
            // resources belong to it: a `modelica://Modelica/...`
            // URI in a model of this directory means a file under
            // this directory, not one under whatever copy happens to
            // be installed. Where the two differ - a checkout on a
            // build machine, an installed library on a desk - the
            // installed copy answered for a library nobody asked
            // about, and every model reading a data file was refused
            // for a file that was there all along.
            let root = std::path::Path::new(path);
            if std::env::var_os(oxidelica_parser::LIBRARY_VARIABLE).is_none() {
                std::env::set_var(oxidelica_parser::LIBRARY_VARIABLE, root);
            }
            oxidelica_parser::library_files_in(root)
        }
        None => oxidelica_parser::library_files(None),
    };
    if files.is_empty() {
        return Err("no Modelica files to read".to_string());
    }
    let mut classes = Vec::new();
    let (mut read, mut unread) = (0usize, 0usize);
    let mut refusals: Vec<(String, String)> = Vec::new();
    // Reading the files is the first quiet minute of the check, so it
    // says how far along it is the same way the models below do.
    let quiet = std::env::var("OXIDELICA_QUIET").is_ok();
    let reading = std::time::Instant::now();
    let tenth = files.len().div_ceil(10).max(1);
    for (at, file) in files.iter().enumerate() {
        if !quiet && at > 0 && at % tenth == 0 {
            eprintln!(
                "  read {at} of {} files, {:.0}s so far",
                files.len(),
                reading.elapsed().as_secs_f64()
            );
        }
        let Ok(source) = std::fs::read_to_string(file) else {
            continue;
        };
        match oxidelica_parser::parse_file(&source) {
            Ok(mut found) => {
                read += 1;
                classes.append(&mut found);
            }
            Err(why) => {
                unread += 1;
                refusals.push((why.message, file.display().to_string()));
            }
        }
    }
    println!("files: {read} read, {unread} not read");
    report(&refusals, "  ", list);
    let models: Vec<String> = classes
        .iter()
        .filter(|c| c.kind.is_model() && !c.partial)
        .filter(|c| match &only {
            // Named outright, whatever it is called and wherever it
            // lives: a model asked for by name is not being sampled
            // out of the examples, it is the question.
            Some(wanted) => &c.name == wanted,
            None => c.name.contains(".Examples.") || c.name.contains(".Test"),
        })
        // The carved-out set, either taken out or made the whole of
        // the check. Applied after the sampling above rather than
        // instead of it, so that the scheduled run measures the same
        // models by the same rule as the main one, minus or plus this
        // list - two rules would be two different measurements.
        .filter(|c| match &without {
            Some(named) => !named.contains(&c.name),
            None => true,
        })
        .filter(|c| match &only_from {
            Some(named) => named.contains(&c.name),
            None => true,
        })
        .map(|c| c.name.clone())
        .collect();
    // A list that named nothing the library holds is a measurement of
    // nothing that would still hold its floors against zero. Say it
    // instead: the likeliest cause is a name misspelt in the file, and
    // a misspelt name in `--without` silently measures the giant it was
    // meant to carve out.
    if let Some(named) = &only_from {
        if models.is_empty() {
            return Err(format!(
                "none of the {} model(s) named by `--only-from` is in this library",
                named.len()
            ));
        }
    }
    // The set a check would read, named and nothing more. The library
    // job is cut into passes whose sets must cover the library between
    // them and not overlap, and a model that fell out of both would
    // otherwise be judged by nobody while every floor still held. The
    // guard asks each pass for its set this way, and the whole library
    // for its set, and compares them by name: the filter is the one the
    // check itself applies, so the answer is the set the check reads.
    if args.iter().any(|arg| arg == "--models") {
        let mut named: Vec<&String> = models.iter().collect();
        named.sort();
        for name in named {
            println!("  model  {name}");
        }
        return Ok(());
    }
    if only.is_some() && models.is_empty() {
        // A name the carved-out set holds is a model of the library all
        // the same, and "no model is called" sent a weather check after
        // a missing class rather than at the flag that brings it back.
        if let (Some(wanted), Some(named)) = (&only, &without) {
            if named.contains(wanted) {
                return Err(format!(
                    "`{wanted}` is in the carved-out set and is left out of this check; \
                     pass --with-heavy to ask for it"
                ));
            }
        }
        return Err(format!(
            "no model of the library is called `{}`",
            only.unwrap_or_default()
        ));
    }
    // Which of them are meant to be run. A library is full of helper
    // models that live under Examples but are parts of examples rather
    // than examples - operational amplifier circuits with open pins,
    // controllers whose parameters the enclosing model sets. Counting
    // those as failures says nothing about the compiler. What marks a
    // real one is what a tool reads: an `experiment` annotation saying
    // how long to run, or the Example icon inherited for the browser.
    let by_name: std::collections::HashMap<&str, &oxidelica_parser::ClassDef> =
        classes.iter().map(|c| (c.name.as_str(), c)).collect();
    let runnable: std::collections::HashSet<&String> = models
        .iter()
        .filter(|name| {
            by_name
                .get(name.as_str())
                .is_some_and(|class| meant_to_run(class, &by_name, 0))
        })
        .collect();
    // Each model is read on its own and tells the others nothing, so
    // they are read at once. What a model comes to is put back in the
    // order the models were listed, so that the report reads the same
    // however many threads did the reading - a rank that moved with
    // the weather would be no measurement at all.
    //
    // Three cores in ten are left alone, and never fewer than one is
    // taken. Reading the standard library takes minutes, and taking
    // every core for all of them leaves the machine it runs on with
    // nothing to answer a keystroke with - the check is something a
    // person waits through, not a batch job. `OXIDELICA_THREADS` says
    // otherwise where the whole machine is the point.
    let hands = std::env::var("OXIDELICA_THREADS")
        .ok()
        .and_then(|given| given.parse().ok())
        .filter(|asked| *asked > 0)
        .unwrap_or_else(|| {
            let cores = std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(1);
            (cores * 7).div_ceil(10).max(1)
        })
        .min(models.len().max(1));
    // Reading a library takes minutes, and a person waiting through it
    // deserves to know it is still going. The count is written to
    // standard error, so nothing that reads the report is disturbed by
    // it, and only on a tenth of the way, so a log that nobody watches
    // holds ten lines rather than a thousand.
    //
    // `OXIDELICA_QUIET` says nothing at all, for a caller that wants
    // the report and no company.
    // A model that falls over is caught below and written into the
    // register. The default hook would print its own page about it
    // first, which says the same thing in the middle of the count and
    // once per model - so the check keeps quiet and lets the register
    // speak. Anything wanting the backtrace asks for it by name with
    // `why`.
    if std::env::var("OXIDELICA_PANIC_LOUD").is_err() {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let done = std::sync::atomic::AtomicUsize::new(0);
    let told = std::sync::atomic::AtomicUsize::new(0);
    let started = std::time::Instant::now();
    let mut answers: Vec<(usize, (Answer, Spent))> = Vec::new();
    std::thread::scope(|threads| {
        let classes = &classes;
        let models = &models;
        let done = &done;
        let told = &told;
        let taken: Vec<_> = (0..hands)
            .map(|hand| {
                // A thread of its own starts with a smaller stack than
                // the one a program starts on, and reading a model is
                // deep work: a class inside a class inside a class,
                // and an expression written out through all of them.
                std::thread::Builder::new()
                    .stack_size(64 * 1024 * 1024)
                    .spawn_scoped(threads, move || {
                        let mut mine = Vec::new();
                        for (at, name) in models.iter().enumerate().skip(hand).step_by(hands) {
                            let traced = std::env::var("OXIDELICA_TRACE").is_ok();
                            if traced {
                                eprintln!("start {name}");
                            }
                            // A model that panics is one line of the
                            // register, not the death of a forty
                            // minute measurement. The check exists to
                            // say how far this compiler gets on a
                            // library, and a compiler that falls over
                            // on one model has said something about
                            // that model - losing the other thousand
                            // answers to hear it is a bad trade.
                            let outcome =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    // A panic to prove the net holds:
                                    // the check must come out with a
                                    // register, not a corpse.
                                    if std::env::var("OXIDELICA_PANIC_ON")
                                        .is_ok_and(|wanted| *name == wanted)
                                    {
                                        panic!("asked to fall over on `{name}`");
                                    }
                                    how_far(classes, name)
                                }));
                            mine.push((
                                at,
                                outcome.unwrap_or_else(|panic| {
                                    let said = panic
                                        .downcast_ref::<String>()
                                        .cloned()
                                        .or_else(|| {
                                            panic.downcast_ref::<&str>().map(|s| (*s).to_string())
                                        })
                                        .unwrap_or_else(|| "no message".to_string());
                                    (
                                        Answer::Refused(format!("panicked: {said}")),
                                        Spent::default(),
                                    )
                                }),
                            ));
                            let now = done.fetch_add(1, Ordering::Relaxed) + 1;
                            if traced {
                                eprintln!("done  {name}");
                            }
                            if quiet {
                                continue;
                            }
                            // Every tenth of the way. Several threads
                            // arrive at once and each would say a
                            // different number, so the one that moves
                            // the mark says the mark rather than its
                            // own count: the line then reads the same
                            // however many hands are at work, and the
                            // tenths come out in their order.
                            let tenth = models.len().div_ceil(10).max(1);
                            let reached = now / tenth;
                            let mut mark = told.load(Ordering::Relaxed);
                            while reached > mark {
                                match told.compare_exchange(
                                    mark,
                                    mark + 1,
                                    Ordering::Relaxed,
                                    Ordering::Relaxed,
                                ) {
                                    Ok(_) => {
                                        let so_far = (mark + 1) * tenth;
                                        eprintln!(
                                            "  read {} of {} models, {:.0}s so far",
                                            so_far.min(models.len()),
                                            models.len(),
                                            started.elapsed().as_secs_f64()
                                        );
                                        mark += 1;
                                    }
                                    Err(moved) => mark = moved,
                                }
                            }
                        }
                        mine
                    })
                    .expect("a thread to read models with")
            })
            .collect();
        for hand in taken {
            answers.extend(hand.join().unwrap_or_default());
        }
    });
    answers.sort_by_key(|(at, _)| *at);
    // The promise made above - the report reads the same however many
    // threads did the reading - rests on this one sort and on the stride
    // each hand walks. Strictly increasing says both hold: the order is
    // the listed one, and no model was answered twice, which is what the
    // stride is for. Asserted because neither breach announces itself.
    // A report whose rank moved with the thread count would still look
    // like a report, and the floors would still read 2671.
    debug_assert!(
        answers.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "the answers are not back in the order the models were listed"
    );
    // The two halves apart, and how many models reached each: what
    // says whether the check grew because more of it passes or because
    // the same work grew slower.
    let mut flattening = std::time::Duration::ZERO;
    let (mut built_time, mut refused_time) = (0.0_f64, 0.0_f64);
    let (mut built_count, mut refused_count) = (0_usize, 0_usize);
    let mut running = std::time::Duration::ZERO;
    let mut ran_count = 0usize;
    // The run half split as the flattening half is: a model refused in
    // the run can burn minutes (FOURBIT) and the total cannot say so.
    let (mut ran_time, mut run_refused_time) = (0.0_f64, 0.0_f64);
    let (mut ran_only, mut run_refused) = (0_usize, 0_usize);
    let mut flattening_work = oxidelica_parser::work::Work::default();
    let mut running_work = oxidelica_parser::work::Work::default();
    let mut loose_jacobians = 0u64;
    let work_each = std::env::var_os("OXIDELICA_WORK_EACH").is_some();
    for (at, (answer, spent)) in &answers {
        flattening += spent.flattening;
        flattening_work = flattening_work.plus(spent.flattening_work);
        // The work of each model by name. A total that moved says that
        // something did and not who: a pair whose points fell by a sixth
        // with the lists one model apart wanted exactly this, and the
        // diff of two such lists names the model.
        // And what each half took on the clock, beside the count of
        // steps: a model whose work is held to no band still spends
        // its seconds in the ratio of the two halves, and the ratio can
        // only leave it out if the report says how many they were.
        if work_each {
            let w = spent.running_work;
            println!(
                "  work  {} {} points {} newton {} jacobians {:.3} ms flattening {:.3} ms running",
                models[*at],
                w.points,
                w.newton,
                w.jacobians,
                spent.flattening.as_secs_f64() * 1000.0,
                spent.running.as_secs_f64() * 1000.0
            );
        }
        let mut run_work = spent.running_work;
        if loose.contains(&models[*at]) {
            loose_jacobians += run_work.jacobians;
            run_work.jacobians = 0;
        }
        running_work = running_work.plus(run_work);
        // The two halves of that total, kept apart. A model refused
        // early costs almost nothing and a model that goes all the
        // way is dear, so a total divided by every model says the
        // same thing as the total: nothing about which of the two
        // moved. Counted apart, the pair answers on its own whether
        // more models are passing or the same work got slower.
        match answer {
            Answer::Refused(_) => {
                refused_time += spent.flattening.as_secs_f64();
                refused_count += 1;
            }
            _ => {
                built_time += spent.flattening.as_secs_f64();
                built_count += 1;
            }
        }
        if !spent.running.is_zero() {
            ran_count += 1;
            match answer {
                Answer::Ran => {
                    ran_time += spent.running.as_secs_f64();
                    ran_only += 1;
                }
                _ => {
                    run_refused_time += spent.running.as_secs_f64();
                    run_refused += 1;
                }
            }
        }
        running += spent.running;
    }
    // The dearest models by name. A total says how much was spent and
    // the two halves say on which kind, but neither says whether the
    // cost is spread over hundreds or sits in five - and those want
    // different answers: a queue instead of stripes for the first, a
    // look at the five for the second.
    // `OXIDELICA_DEAREST` is the twelve dearest to flatten, kept for
    // what already calls it; `--slow N` is the same question asked of
    // both halves, because a run that grew slower is not answered by
    // a list of models that were dear to flatten.
    let dearest = std::env::var("OXIDELICA_DEAREST").is_ok();
    if dearest || slow > 0 {
        let many = if slow > 0 { slow } else { 12 };
        let mut by_cost: Vec<(&String, f64)> = answers
            .iter()
            .map(|(at, (_, spent))| (&models[*at], spent.flattening.as_secs_f64()))
            .collect();
        by_cost.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, seconds) in by_cost.iter().take(many) {
            println!("  dearest {seconds:8.1}s  {name}");
        }
        if slow > 0 {
            // The run half apart. A model that never reached it spent
            // no time there, and printing a column of zeroes would
            // bury the handful that matter, so only what ran is
            // ranked.
            let mut by_run: Vec<(&String, f64)> = answers
                .iter()
                .filter(|(_, (_, spent))| !spent.running.is_zero())
                .map(|(at, (_, spent))| (&models[*at], spent.running.as_secs_f64()))
                .collect();
            by_run.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (name, seconds) in by_run.iter().take(many) {
                println!("  slowest run {seconds:8.1}s  {name}");
            }
            println!("  {}", swap_refusals_line());
        }
    }
    let answers: Vec<(usize, Answer)> = answers
        .into_iter()
        .map(|(at, (answer, _))| (at, answer))
        .collect();

    let mut flat: Vec<&String> = Vec::new();
    let mut why_not: Vec<(String, String)> = Vec::new();
    let mut ran: Vec<&String> = Vec::new();
    let mut would_not_run: Vec<(String, String)> = Vec::new();
    for (at, answer) in answers {
        let name = &models[at];
        match answer {
            Answer::Refused(why) => why_not.push((why, name.clone())),
            Answer::Flat(why) => {
                flat.push(name);
                would_not_run.push((why, name.clone()));
            }
            Answer::Ran => {
                flat.push(name);
                ran.push(name);
            }
        }
    }
    println!(
        "classes: {}; example models: {}, of which {} flatten and {} run",
        classes.len(),
        models.len(),
        flat.len(),
        ran.len()
    );
    let runnable_flat = flat.iter().filter(|name| runnable.contains(**name)).count();
    let runnable_ran = ran.iter().filter(|name| runnable.contains(**name)).count();
    println!(
        "runnable examples (experiment or Example icon): {}, of which {} flatten and {} run",
        runnable.len(),
        runnable_flat,
        runnable_ran
    );
    // What the work cost, by the half it was spent on and per model
    // that reached that half. The total alone cannot tell more models
    // passing - which is what makes it longer, since the ones that
    // newly pass are the dear ones - from the same work grown slower.
    // Per model it can: that number moving is a change in the
    // compiler, and the total moving alone is a change in coverage.
    let per = |spent: std::time::Duration, count: usize| match count {
        0 => 0.0,
        count => spent.as_secs_f64() * 1000.0 / count as f64,
    };
    println!(
        "time: flattening {:.0}s over {} models ({:.0}ms each); \
         running {:.0}s over {} ({:.0}ms each)",
        flattening.as_secs_f64(),
        models.len(),
        per(flattening, models.len()),
        running.as_secs_f64(),
        ran_count,
        per(running, ran_count)
    );
    // What the two halves cost, and how many reached each: the pair
    // that says whether coverage grew or the same work slowed.
    let each = |seconds: f64, count: usize| match count {
        0 => 0.0,
        count => seconds * 1000.0 / count as f64,
    };
    println!(
        "        of which built {built_time:.0}s over {built_count} ({:.0}ms each); \
         refused {refused_time:.0}s over {refused_count} ({:.0}ms each)",
        each(built_time, built_count),
        each(refused_time, refused_count)
    );
    println!(
        "        of which ran {ran_time:.0}s over {ran_only} ({:.0}ms each); \
         refused at run {run_refused_time:.0}s over {run_refused} ({:.0}ms each)",
        each(ran_time, ran_only),
        each(run_refused_time, run_refused)
    );
    // The same two halves counted in steps rather than seconds. The
    // clock over one binary and one library has come out twice as long
    // on one run as on the next, so it can only hold a catastrophe; the
    // steps come out the same to the digit, so they can hold a ratchet
    // a few percent wide.
    println!(
        "work: flattening {} classes, {} expansions, {} bodies, {} names; \
         running {} points, {} newton, {} jacobians, {} jacobians apart, {} damped",
        flattening_work.instantiated,
        flattening_work.expanded,
        flattening_work.inlined,
        flattening_work.names,
        running_work.points,
        running_work.newton,
        running_work.jacobians,
        loose_jacobians,
        running_work.damped
    );
    // The reduction of the index on a line of its own: a model can burn
    // most of an hour there with every count above at zero, and the
    // line above is read by the floor script, which this one leaves be.
    println!(
        "reduction: {} passes, {} equations scanned, {} candidates",
        running_work.reductions, running_work.reduction_eqs, running_work.reduction_candidates
    );
    // The simplifier on a line of its own as well: the MultiBody
    // refusals spend their seconds there with the counts above near zero.
    println!(
        "symbolic: {} simplify, {} nodes",
        running_work.simplify_calls, running_work.simplify_nodes
    );
    // Substitution and differentiation beside it, on a line of their
    // own so that nothing reading the one above has to learn a field:
    // RevoluteConstraint visits four nodes substituting for every one
    // it simplifies (m799).
    println!(
        "rewrites: {} substitute nodes, {} differentiate nodes",
        running_work.substitute_nodes, running_work.diff_nodes
    );
    if list {
        let mut named: Vec<&&String> = flat.iter().collect();
        named.sort();
        for name in named {
            println!("  flat  {name}");
        }
        // Which models ran, and not only how many. The counts differ
        // between one machine and another - a model that runs on the
        // build machine and not on a desk is a real difference, and
        // without the names there is nothing to subtract to find it.
        let mut ran_named: Vec<&&String> = ran.iter().collect();
        ran_named.sort();
        for name in ran_named {
            println!("  ran   {name}");
        }
    }
    // What a model was refused for, model by model rather than gathered
    // into kinds. A count of a kind is the number of models standing at
    // that barrier, not the number a fix would release: behind one
    // barrier there is often another, and only the names say which
    // model is where. This is what to read before choosing what to
    // work on.
    if refused_each {
        let mut each: Vec<&(String, String)> = why_not.iter().collect();
        each.sort_by(|a, b| a.1.cmp(&b.1));
        for (why, name) in each {
            let why = why.replace('\n', " ");
            let part = part_mark(&runnable, name);
            println!("  refused  {name}{part}\t{why}");
        }
    }
    report(&why_not, "  ", list);
    println!("of the {} that flatten, {} run:", flat.len(), ran.len());
    // The same, for a model that was built and then would not run.
    // These are the larger half now - the models that flatten outnumber
    // the ones that run two to one - and until this was printed the
    // only way to see what they stand at was one model at a time.
    if refused_each {
        let mut each: Vec<&(String, String)> = would_not_run.iter().collect();
        each.sort_by(|a, b| a.1.cmp(&b.1));
        for (why, name) in each {
            let why = why.replace('\n', " ");
            let part = part_mark(&runnable, name);
            println!("  built    {name}{part}\t{why}");
        }
    }
    report(&would_not_run, "  ", list);
    Ok(())
}

/// The mark a line of `--refused` carries for a model that is not
/// written to be run on its own - no `experiment`, no Example icon. Such
/// a class is finished by whoever instantiates it, so its refusal is
/// often right, and a queue that read it as work read work that does
/// not exist: twenty-two of the top rows of the register were classes
/// of that kind. The mark goes after the name and before the tab, so a
/// reader that takes the reason from after the tab reads what it did.
fn part_mark(runnable: &std::collections::HashSet<&String>, name: &String) -> &'static str {
    if runnable.contains(name) {
        ""
    } else {
        " (part)"
    }
}

/// Whether a model is written to be run, rather than to be a part of
/// something else that is.
///
/// Two things say so, and either is enough: an `experiment` annotation
/// with a stop time, which is a tool being told how long to run it, and
/// the `Icons.Example` icon, which is a model asking to be shown in the
/// browser as an example. The icon is often inherited through a local
/// template - `extends ExampleTemplate` where the template extends the
/// icon - so the extends chain is walked, resolving a written base
/// either by its full name or by its tail against the classes in view.
fn meant_to_run(
    class: &oxidelica_parser::ClassDef,
    by_name: &std::collections::HashMap<&str, &oxidelica_parser::ClassDef>,
    depth: usize,
) -> bool {
    if class.experiment.stop_time.is_some() {
        return true;
    }
    if depth > 8 {
        return false;
    }
    class.extends.iter().any(|ext| {
        if ext.base.contains("Icons.Example") {
            return true;
        }
        let named = by_name.get(ext.base.as_str()).copied().or_else(|| {
            let tail = format!(".{}", ext.base);
            by_name
                .iter()
                .find(|(name, _)| name.ends_with(&tail))
                .map(|(_, class)| *class)
        });
        named.is_some_and(|base| meant_to_run(base, by_name, depth + 1))
    })
}

/// The reasons that came up most, with how often each did and one of
/// the things it came up on - which is where to start reading.
fn report(reasons: &[(String, String)], indent: &str, all: bool) {
    let mut counted: std::collections::BTreeMap<&str, (usize, &str)> =
        std::collections::BTreeMap::new();
    for (reason, what) in reasons {
        // The head of the message is what groups them: the tail names
        // the class or the token, and would make every one its own.
        let head = &reason[..reason.len().min(60)];
        let entry = counted.entry(head).or_insert((0, what.as_str()));
        entry.0 += 1;
    }
    let mut ranked: Vec<(&&str, &(usize, &str))> = counted.iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
    // Ten is enough to say what to work on next; the whole of it is
    // what says how long the tail is, and `--list` is the flag for
    // wanting everything.
    let shown = match all {
        true => ranked.len(),
        false => 10,
    };
    for (reason, (count, what)) in ranked.iter().take(shown) {
        println!("{indent}{count:5}  {reason}");
        println!("{indent}       first on {what}");
    }
    if ranked.len() > shown {
        println!("{indent}       and {} more kind(s)", ranked.len() - shown);
    }
}

/// How far one model got.
enum Answer {
    /// Flattening said no, and why.
    Refused(String),
    /// It flattened, and then would not run, and why.
    Flat(String),
    /// It flattened and took its steps.
    Ran,
}

/// Read one model as far as it goes.
fn how_far(classes: &[oxidelica_parser::ClassDef], name: &str) -> (Answer, Spent) {
    let mut spent = Spent::default();
    let before = oxidelica_parser::work::Work::here();
    let started = std::time::Instant::now();
    let flattened = oxidelica_parser::flatten_named(classes, name);
    spent.flattening = started.elapsed();
    let flattened_at = oxidelica_parser::work::Work::here();
    spent.flattening_work = flattened_at.since(before);
    match flattened {
        // Flattening is not the whole of it. A flat model still has to
        // come out as something that runs, and a model that flattens
        // into equations nothing can solve is one this compiler has
        // said nothing true about.
        Ok(model) => {
            let started = std::time::Instant::now();
            let ran = run_a_little(&model);
            spent.running = started.elapsed();
            spent.running_work = oxidelica_parser::work::Work::here().since(flattened_at);
            match ran {
                Ok(()) => (Answer::Ran, spent),
                Err(why) => (Answer::Flat(why), spent),
            }
        }
        Err(why) => (Answer::Refused(why), spent),
    }
}

/// How long one model took, by the half of the work it was spent on.
///
/// The whole check grows longer as more models pass, since a model
/// that used to be refused early now goes through everything - and the
/// ones that newly pass are the dear ones, which is why they were
/// stuck. Watching the total alone cannot tell that from the same work
/// grown slower, so the halves are counted apart and reported against
/// the number of models that reached each.
#[derive(Default, Clone, Copy)]
struct Spent {
    flattening: std::time::Duration,
    running: std::time::Duration,
    /// The steps flattening took, which unlike the time come out the
    /// same on every run of one binary over one library.
    flattening_work: oxidelica_parser::work::Work,
    /// The steps the run took, counted the same way.
    running_work: oxidelica_parser::work::Work,
}

/// Take a flat model as far as a few steps of a run.
///
/// A model that flattens has not been shown to be worth anything yet:
/// the equations still have to come out as something solvable, and the
/// first steps are where an unbalanced system, a name nothing settles
/// or a call nobody can answer makes itself known. Running to the end
/// would say more and cost minutes apiece; what is asked here is the
/// cheap half of the question.
fn run_a_little(model: &oxidelica_parser::Model) -> Result<(), String> {
    let first = compile(model)
        .map_err(|e| e.to_string())
        .and_then(ten_steps);
    let refused = match first {
        Ok(()) => return Ok(()),
        Err(refused) => refused,
    };
    if !swap_may_help(&refused) {
        return Err(refused);
    }
    // A volume whose preferred states nothing differentiates keeps the
    // balances' states and solves its pressure in a loop that can stall.
    // The swap is tried only here, on a model whose start or run already
    // refused that way, so a model that runs never meets it; and
    // whatever the second attempt says, the model answers with its
    // first refusal.
    let Ok(mut second) = oxidelica_sim::compile_with_state_swap(model) else {
        return Err(refused);
    };
    second.max_newton_total = SWAP_NEWTON_CEILING;
    second.max_newton_stalled = swap_stall_ceiling();
    second.max_walks_stalled = swap_walk_stall_ceiling();
    ten_steps(second).map_err(|again| {
        count_swap_refusal(&again);
        refused
    })
}

/// Second attempts the walk window stopped, and second attempts that
/// refused any other way. The model still answers with its first
/// refusal, so without these nobody can tell from a print whether the
/// window cut a retry; they are printed under `--slow` and change no
/// refusal.
static SWAP_WINDOW_CUTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SWAP_OTHER_REFUSALS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn count_swap_refusal(again: &str) {
    let counter = if again.contains(" bodies without getting past t = ") {
        &SWAP_WINDOW_CUTS
    } else {
        &SWAP_OTHER_REFUSALS
    };
    counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn swap_refusals_line() -> String {
    format!(
        "swap retries refused: {} by the walk window, {} otherwise",
        SWAP_WINDOW_CUTS.load(std::sync::atomic::Ordering::Relaxed),
        SWAP_OTHER_REFUSALS.load(std::sync::atomic::Ordering::Relaxed)
    )
}

/// The cheap half of a run: ten of the model's steps.
fn ten_steps(mut compiled: oxidelica_sim::CompiledModel) -> Result<(), String> {
    // Ten steps of whatever the model calls a step, and never past
    // where the model itself stops: a model asking for a long run is
    // not made to do one, and one asking for a short run is not made
    // to overrun it.
    compiled.stop_time = (compiled.step * 10.0).min(compiled.stop_time);
    compiled.simulate().map(|_| ()).map_err(|e| e.to_string())
}

/// Newton iterations the second attempt may take over its ten steps.
/// Counted, not timed, so the desk and the build machine stop it at the
/// same place. The six models it was built for took at most 15891
/// (`BranchingPipes2`), so twice that keeps them with room and caps
/// what a refusal that the swap does not help can cost.
const SWAP_NEWTON_CEILING: usize = 5_000;

/// Newton iterations the second attempt may take without getting past
/// the latest time it has reached. Traced on the nine fluid models
/// with the swap's signature: the five it rescues stand still for at
/// most 2171 (`BranchingPipes1`) before moving on, and the four it
/// does not stand still from about t = 8e-4 to the end, 3294 and more.
/// `OXIDELICA_SWAP_STALL` sets it for a measurement; 0 turns it off.
const SWAP_STALL_CEILING: usize = 2_500;

fn swap_stall_ceiling() -> usize {
    stall_ceiling_from(std::env::var("OXIDELICA_SWAP_STALL").ok().as_deref())
}

fn stall_ceiling_from(setting: Option<&str>) -> usize {
    match setting.and_then(|v| v.parse().ok()) {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => SWAP_STALL_CEILING,
    }
}

/// Bodies the second attempt may walk without getting past the latest
/// time it has reached. The Newton window above does not see what one
/// iteration costs, and where a residual walks the IF97 properties one
/// iteration is a thousand walks or more: `DynamicPipesAndFittings`
/// stood still 192 iterations, well under 2500, while walking more than
/// 13.2 million bodies, and its retry burned 2279.8 s of the heavy run.
/// Counted on 17 November (`/tmp/m704/p2_*.txt`), the six models the
/// retry buys stand still for at most: `BranchingPipes1` 2098089,
/// `BranchingPipes12`, `13`, `14` and
/// `TestMixingVolumesPressureStates` about 1.05 million,
/// `SeriesPipes2` 0.53 million. The count is deterministic: three runs
/// of `BranchingPipes1` gave 2098089 to the digit
/// (`/tmp/m705/p2_bp1_*.txt`), so there is no spread to keep a margin
/// over, only the coarseness of the probe's print, which put the peak
/// below 3.0 million. Eight million is more than two and a half times
/// that bound and still under two thirds of what
/// `DynamicPipesAndFittings` was seen walking.
/// `OXIDELICA_SWAP_WALK_STALL` sets it; 0 turns it off.
const SWAP_WALK_STALL_CEILING: u64 = 8_000_000;

fn swap_walk_stall_ceiling() -> u64 {
    walk_stall_ceiling_from(std::env::var("OXIDELICA_SWAP_WALK_STALL").ok().as_deref())
}

fn walk_stall_ceiling_from(setting: Option<&str>) -> u64 {
    match setting.and_then(|v| v.parse().ok()) {
        Some(0) => u64::MAX,
        Some(n) => n,
        None => SWAP_WALK_STALL_CEILING,
    }
}

/// Whether a refusal is the kind the state swap answers: an algebraic
/// loop that would not converge, which is where a volume solving its
/// pressure from (m, U) stalls.
fn swap_may_help(refused: &str) -> bool {
    (refused.contains("the Newton direction of algebraic loop")
        || refused.contains("singular Jacobian in algebraic loop"))
        && (refused.contains("medium.p\"") || refused.contains("mediums["))
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    fn flat(source: &str) -> oxidelica_parser::Model {
        oxidelica_parser::parse_model(source).unwrap()
    }

    #[test]
    fn the_stall_ceiling_is_read_with_zero_for_none() {
        assert_eq!(stall_ceiling_from(None), SWAP_STALL_CEILING);
        assert_eq!(stall_ceiling_from(Some("0")), usize::MAX);
        assert_eq!(stall_ceiling_from(Some("700")), 700);
        assert_eq!(stall_ceiling_from(Some("many")), SWAP_STALL_CEILING);
        assert_eq!(walk_stall_ceiling_from(None), SWAP_WALK_STALL_CEILING);
        assert_eq!(walk_stall_ceiling_from(Some("0")), u64::MAX);
        assert_eq!(walk_stall_ceiling_from(Some("700")), 700);
    }

    #[test]
    fn only_a_loop_that_would_not_converge_is_given_the_swap() {
        assert!(swap_may_help(
            "the Newton direction of algebraic loop [\"v.medium.p\"] does not reduce the residual"
        ));
        assert!(swap_may_help(
            "singular Jacobian in algebraic loop [\"pipe.mediums[1].p\"]"
        ));
        assert!(!swap_may_help(
            "singular Jacobian in algebraic loop [\"body.w\"]"
        ));
        assert!(!swap_may_help("step size underflow at t = 0.000000"));
    }

    #[test]
    fn a_model_that_runs_is_answered_without_a_second_attempt() {
        let model = flat(
            "model R Real x(start = 1, fixed = true); equation der(x) = -x; \
             annotation(experiment(StopTime = 1.0, Interval = 0.1)); end R;",
        );
        assert!(run_a_little(&model).is_ok());
    }

    #[test]
    fn a_refusal_the_swap_cannot_help_comes_back_as_it_was() {
        // No algebraic loop here: the first refusal stands, unretried.
        let model = flat(
            "model U Real x(start = 1, fixed = true); equation der(x) = 1 / (1 - time * 20); \
             annotation(experiment(StopTime = 1.0, Interval = 0.1)); end U;",
        );
        let first = compile(&model).map(|mut c| {
            c.stop_time = (c.step * 10.0).min(c.stop_time);
            c.simulate().map(|_| ()).map_err(|e| e.to_string())
        });
        if let Ok(Err(first)) = first {
            assert_eq!(run_a_little(&model).unwrap_err(), first);
        }
    }

    #[test]
    fn a_second_attempt_that_also_fails_answers_with_the_first_refusal() {
        // A loop that stalls at t = 0.2, so the swap is tried; nothing
        // here is preferred, the second attempt stalls the same way, and
        // what comes back is the refusal of the first.
        let model = flat(
            "model A model B Real p(start = 1); end B; B medium; Real y; \
             equation medium.p^2 + y = 1 - time * 10; y = medium.p^2; \
             annotation(experiment(StopTime = 1.0, Interval = 0.1)); end A;",
        );
        let refused = compile(&model)
            .map_err(|e| e.to_string())
            .and_then(ten_steps)
            .unwrap_err();
        assert!(swap_may_help(&refused), "{refused}");
        assert_eq!(run_a_little(&model).unwrap_err(), refused);
    }

    #[test]
    fn a_swap_refusal_is_counted_by_whether_the_walk_window_cut_it() {
        let before = swap_refusals_line();
        count_swap_refusal("`A` walked more than 8 bodies without getting past t = 0.2");
        count_swap_refusal("`A` spent more than 9 Newton iterations in the whole run");
        let after = swap_refusals_line();
        assert_ne!(before, after);
        assert!(after.starts_with("swap retries refused: "), "{after}");
        assert!(SWAP_WINDOW_CUTS.load(std::sync::atomic::Ordering::Relaxed) >= 1);
        assert!(SWAP_OTHER_REFUSALS.load(std::sync::atomic::Ordering::Relaxed) >= 1);
    }

    #[test]
    fn a_stalled_loop_over_a_preferred_state_runs_under_the_swap() {
        let model = flat(
            "model S model B Real p(start = -1.5, fixed = true, \
             stateSelect = StateSelect.prefer); end B; \
             Real m(start = 2.2); B medium; \
             equation der(m) = -1; m = medium.p^3 - 3*medium.p; \
             annotation(experiment(StopTime = 1.0, Interval = 0.1)); end S;",
        );
        let refused = compile(&model)
            .map_err(|e| e.to_string())
            .and_then(ten_steps)
            .unwrap_err();
        assert!(swap_may_help(&refused), "{refused}");
        assert!(run_a_little(&model).is_ok());
    }
}
