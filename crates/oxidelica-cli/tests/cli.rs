//! CLI integration tests: they run the real `oxidelica` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidelica"))
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A per-test temporary file removed on drop.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, content: &str) -> TempFile {
        let path =
            std::env::temp_dir().join(format!("oxidelica-test-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        TempFile(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn no_args_prints_usage() {
    let out = bin().output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Usage"));
}

#[test]
fn unknown_command_prints_usage() {
    let out = bin().arg("frobnicate").output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Usage"));
}

#[test]
fn parse_dumps_model_structure() {
    let out = bin()
        .args(["parse", example("pendulum.mo").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("model Pendulum"));
    assert!(text.contains("states (2)"));
    assert!(text.contains("algebraic (2)"));
    assert!(text.contains("g = 9.81"));
}

#[test]
fn an_evaluate_offer_declined_is_said_in_full() {
    // The note a declined `Evaluate` offer prints is the only thing a
    // person sees of that decision, and it went untested: a panic put
    // in the branch that writes it was reached by none of the suite's
    // tests. Held to its whole text rather than to a phrase, because
    // each of its three halves answers a different question - which
    // parameter made the offer, which expression stopped the settling,
    // and what became of the parameter instead.
    let bound = TempFile::new(
        "evaluate-declined.mo",
        "model M parameter Real q; \
         parameter Real p = q annotation(Evaluate = true); \
         Real y; equation y = p; end M;",
    );
    let text = stderr(&bin().args(["parse", bound.path()]).output().unwrap());
    assert_eq!(
        text.lines().find(|line| line.starts_with("note:")),
        Some(
            "note: `p` asks to be evaluated before the run, and its value is not one the \
             compiler can work out: it is bound to `Ref(\"q\")`; it is carried into the run \
             instead"
        ),
        "{text}"
    );
    // And the refusal that follows is the run's verdict on a model with
    // a hole in it, not the flattener's on the annotation: 18.3 calls
    // `Evaluate` a proposal, so declining it is no broken law.
    assert!(text.contains("error: parameter q has no value"), "{text}");
    assert!(!text.contains("error: `p` asks"), "{text}");

    // A parameter bound to nothing at all takes the other half of the
    // sentence, and that half is the one that says the binding is
    // absent rather than unreadable.
    let unbound = TempFile::new(
        "evaluate-unbound.mo",
        "model M parameter Real p annotation(Evaluate = true); \
         Real y; equation y = p; end M;",
    );
    let text = stderr(&bin().args(["parse", unbound.path()]).output().unwrap());
    assert_eq!(
        text.lines().find(|line| line.starts_with("note:")),
        Some(
            "note: `p` asks to be evaluated before the run, and its value is not one the \
             compiler can work out: it is bound to nothing; it is carried into the run instead"
        ),
        "{text}"
    );

    // The same pipe on an offer the compiler accepts, so that the two
    // assertions above are known to be about a declined offer and not
    // about any `Evaluate` annotation whatever.
    let settled = TempFile::new(
        "evaluate-settled.mo",
        "model M parameter Real q = 2; \
         parameter Real p = q annotation(Evaluate = true); \
         Real y; equation y = p; end M;",
    );
    let out = bin().args(["parse", settled.path()]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("note:"), "{}", stderr(&out));
    assert!(stdout(&out).contains("p = 2"), "{}", stdout(&out));
}

#[test]
fn why_says_where_a_value_comes_from() {
    let model = TempFile::new(
        "why.mo",
        "model M parameter Real k(unit = \"m\") = 3; Real x(start = 1); \
         Real y; equation der(x) = -k * x; y = x + k; end M;",
    );
    let out = bin().args(["why", model.path(), "k"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    // What it was declared as, what gave it a value, and the unit it
    // carries: the three things asked of a parameter.
    assert!(text.contains("parameter Real k"), "{text}");
    assert!(text.contains("bound to: 3"), "{text}");
    assert!(text.contains("unit: m"), "{text}");
    // Every equation naming it, on either side.
    assert!(text.contains("y = x + k"), "{text}");
    assert!(text.contains("der(x) = -(k * x)"), "{text}");
    assert!(text.contains("a parameter worth 3"), "{text}");

    // A state is named as one, and its start is shown.
    let out = bin().args(["why", model.path(), "x"]).output().unwrap();
    let text = stdout(&out);
    assert!(text.contains("start: 1"), "{text}");
    assert!(text.contains("a state of the run"), "{text}");

    // An algebraic variable likewise.
    let out = bin().args(["why", model.path(), "y"]).output().unwrap();
    assert!(
        stdout(&out).contains("an algebraic variable of the run"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn why_says_so_when_there_is_nothing_to_say() {
    let model = TempFile::new(
        "why-nothing.mo",
        "model M Real x(start = 1); equation der(x) = -x; end M;",
    );
    let out = bin()
        .args(["why", model.path(), "nowhere"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("declared: nowhere"), "{text}");
    assert!(text.contains("no equation of the flat model"), "{text}");

    // A model the compiler will not take is still worth asking about:
    // the declaration is there to read even where the run is not.
    let broken = TempFile::new(
        "why-broken.mo",
        "model M parameter Real a = missing; Real x; equation x = a; end M;",
    );
    let out = bin().args(["why", broken.path(), "a"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("bound to: missing"), "{text}");
    assert!(text.contains("the compiler refused"), "{text}");
}

#[test]
fn why_wants_a_model_and_a_variable() {
    let out = bin().arg("why").output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Usage"));

    let model = TempFile::new("why-alone.mo", "model M Real x; equation x = 1; end M;");
    let out = bin().args(["why", model.path()]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Usage"));

    // A name that is neither a file nor a class of the libraries says
    // which of the two it failed to be.
    let out = bin()
        .args(["why", "Nowhere.At.All", "x"])
        .env("OXIDELICA_LIB", "")
        .env("MODELICAPATH", "")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = stderr(&out);
    assert!(text.contains("Nowhere.At.All"), "{text}");
}

#[test]
fn why_reads_a_record_field_by_field() {
    // Asking about a record asks about the fields underneath it, which
    // is where a value goes missing.
    let model = TempFile::new(
        "why-record.mo",
        "record P parameter Real a = 1; parameter Real b = 2; end P; \
         model M parameter P p; Real x; equation x = p.a + p.b; end M;",
    );
    let out = bin().args(["why", model.path(), "p"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("p.a"), "{text}");
    assert!(text.contains("p.b"), "{text}");
    assert!(text.contains("inside: p"), "{text}");
}

#[test]
fn why_finds_the_when_that_settles_a_discrete_variable() {
    let model = TempFile::new(
        "why-when.mo",
        "model M discrete Real held(start = 0); Real x; \
         equation x = time; \
         when time > 0.5 then held = x; end when; end M;",
    );
    let out = bin().args(["why", model.path(), "held"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("discrete Real held"), "{text}");
    assert!(text.contains("when time > 0.5: held = x"), "{text}");
}

#[test]
fn why_finds_the_binding_that_uses_a_name() {
    // A parameter of a record is read by another declaration's binding
    // and by nothing else: no equation of the flat model names it. An
    // instrument that reads only the equations answers "named by no
    // equation" about the very name the compiler is refusing to
    // evaluate, which reads as "this name does not exist".
    let model = TempFile::new(
        "why-binding.mo",
        "record D parameter Real R; end D; \
         model M parameter D d; parameter Real r = d.R; Real x; \
         equation x = r; end M;",
    );
    let out = bin().args(["why", model.path(), "d.R"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("binding: r = d.R"), "{text}");
    assert!(!text.contains("named by: no equation"), "{text}");
}

#[test]
fn simulate_writes_csv_to_stdout() {
    let out = bin()
        .args([
            "simulate",
            example("decay.mo").to_str().unwrap(),
            "--stop",
            "1",
            "--dt",
            "0.1",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert!(csv.starts_with("time,x"));
    assert_eq!(csv.lines().count(), 12); // header + 11 points (0..=1, step 0.1)
    assert!(stderr(&out).contains("final point"));
}

#[test]
fn simulate_writes_csv_to_file() {
    let result = std::env::temp_dir().join(format!("oxidelica-out-{}.csv", std::process::id()));
    let out = bin()
        .args([
            "simulate",
            example("decay.mo").to_str().unwrap(),
            "-o",
            result.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("steps in"));
    let written = std::fs::read_to_string(&result).unwrap();
    assert!(written.starts_with("time,x"));
    let _ = std::fs::remove_file(result);
}

#[test]
fn the_solver_may_be_chosen_on_the_command_line() {
    let decay = example("decay.mo");
    let decay = decay.to_str().unwrap();
    for name in ["auto", "dopri45", "rk4", "bdf"] {
        let out = bin()
            .args(["simulate", decay, "--solver", name, "--stop", "0.5"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: {}", stderr(&out));
        assert!(stderr(&out).contains("final point:"), "{name}");
    }
    let out = bin()
        .args(["simulate", decay, "--solver", "nonsense"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unknown solver `nonsense`"));
}

#[test]
fn the_tolerance_on_the_command_line_beats_the_annotation() {
    // The model asks for a coarse tolerance; the flag asks for a fine
    // one, and the fine one is what the run used - both by its own word
    // and by an answer that lands on e^-1 where the coarse one does not.
    let model = TempFile::new(
        "tolerance-flag.mo",
        "model D Real x(start = 1, fixed = true); equation der(x) = -x; \
         annotation(experiment(StopTime = 1, Tolerance = 1e-1)); end D;",
    );
    let final_x = |out: &Output| -> f64 {
        let text = stderr(out);
        let line = text
            .lines()
            .find(|l| l.starts_with("final point:"))
            .unwrap_or_else(|| panic!("{text}"));
        line.split("x = ").nth(1).unwrap().trim().parse().unwrap()
    };
    let exact = (-1.0f64).exp();

    let coarse = bin()
        .args(["simulate", model.path(), "--solver", "dopri45"])
        .output()
        .unwrap();
    assert!(coarse.status.success(), "{}", stderr(&coarse));
    assert!(
        stderr(&coarse).contains("tolerance: 1e-1"),
        "{}",
        stderr(&coarse)
    );

    let fine = bin()
        .args([
            "simulate",
            model.path(),
            "--solver",
            "dopri45",
            "--tolerance",
            "1e-10",
        ])
        .output()
        .unwrap();
    assert!(fine.status.success(), "{}", stderr(&fine));
    assert!(
        stderr(&fine).contains("tolerance: 1e-10"),
        "{}",
        stderr(&fine)
    );
    assert!((final_x(&fine) - exact).abs() < 1e-6, "{}", final_x(&fine));

    for bad in ["0", "-1", "nan", "abc"] {
        let out = bin()
            .args(["simulate", model.path(), "--tolerance", bad])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{bad}");
        assert!(stderr(&out).contains("--tolerance"), "{bad}");
    }
}

#[test]
fn a_run_that_stops_early_says_so() {
    // `terminate` ends the run, and the message reaches the terminal.
    let ball = example("bouncing_ball.mo");
    let out = bin()
        .args(["simulate", ball.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stderr(&out).contains("final point:"));
}

#[test]
fn simulate_reports_flag_errors() {
    let decay = example("decay.mo");
    let decay = decay.to_str().unwrap();

    let out = bin().args(["simulate", decay, "--stop"]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("requires a value"));

    let out = bin()
        .args(["simulate", decay, "--stop", "abc"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--stop"));

    let out = bin()
        .args(["simulate", decay, "--nonsense"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unknown flag"));

    let out = bin().args(["simulate", decay, "--dt"]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("requires a value"));

    let out = bin()
        .args(["simulate", decay, "--dt", "xyz"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--dt"));

    let out = bin().args(["simulate", decay, "-o"]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("requires a value"));
}

#[test]
fn missing_file_is_reported() {
    let out = bin()
        .args(["simulate", "/nonexistent/model.mo"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("cannot read"));
}

#[test]
fn parse_error_is_reported_with_line() {
    let bad = TempFile::new("bad.mo", "model M Real x end");
    let out = bin().args(["parse", bad.path()]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("line"));
}

#[test]
fn compile_error_is_reported() {
    let bad = TempFile::new("nocov.mo", "model M Real x; Real y; equation x = 1; end M;");
    let out = bin().args(["simulate", bad.path()]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unbalanced"));
}

#[test]
fn simulation_runtime_error_is_reported() {
    let bad = TempFile::new("runtime.mo", "model M Real y; equation y = frob(1); end M;");
    let out = bin().args(["simulate", bad.path()]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unknown function"));
}

#[test]
fn output_write_error_is_reported() {
    let out = bin()
        .args([
            "simulate",
            example("decay.mo").to_str().unwrap(),
            "-o",
            "/nonexistent/dir/out.csv",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("cannot write"));
}

/// A throwaway directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path =
            std::env::temp_dir().join(format!("oxidelica-lib-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_library_is_measured_by_reading_it() {
    let library = TempDir::new("check");
    std::fs::write(
        library.0.join("Good.mo"),
        "package Good package Examples model Run Real x(start = 1); \
         equation der(x) = -x; end Run; end Examples; end Good;",
    )
    .unwrap();
    std::fs::write(library.0.join("Bad.mo"), "model B Real x @ 1; end B;").unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("1 read, 1 not read"), "{text}");
    assert!(text.contains("1, of which 1 flatten"), "{text}");
}

#[test]
fn a_library_counts_its_runnable_examples_apart() {
    let library = TempDir::new("runnable");
    // Three example models: one marked by an experiment annotation, one
    // by the Example icon inherited through a local template, and one
    // helper that neither asks to be run nor can be - it has no value
    // for its parameter. Only the helper may fail without the check
    // saying the library got worse.
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib            package Icons partial model Example end Example; end Icons;            partial model Template extends Lib.Icons.Example; end Template;            package Examples              model ByExperiment Real x(start = 1); equation der(x) = -x;                annotation(experiment(StopTime = 1)); end ByExperiment;              model ByIcon extends Lib.Template; Real x(start = 1);                equation der(x) = -x; end ByIcon;              model Helper parameter Real k; Real u; equation der(u) = -k * u; end Helper;            end Examples;          end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    // All three are examples by their path; the helper drags the plain
    // run count down to two.
    assert!(
        text.contains("example models: 3, of which 3 flatten and 2 run"),
        "{text}"
    );
    // The runnable count leaves the helper out: both real examples run,
    // and the line says two of two rather than two of three.
    assert!(
        text.contains(
            "runnable examples (experiment or Example icon): 2, of which 2 flatten and 2 run"
        ),
        "{text}"
    );
}

/// A library with two examples and a file naming one of them, which is
/// the shape both halves of the heavy-model arrangement are asked in.
fn two_examples_and_a_list(name: &str) -> (TempDir, std::path::PathBuf) {
    let library = TempDir::new(name);
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Cheap Real x(start = 1); equation der(x) = -x; end Cheap; \
         model Dear Real y(start = 1); equation der(y) = -y; end Dear; \
         end Examples; end Lib;",
    )
    .unwrap();
    let list = library.0.join("heavy.txt");
    std::fs::write(&list, "# a note\n\nLib.Examples.Dear\n").unwrap();
    (library, list)
}

#[test]
fn a_named_set_of_models_is_taken_out_of_the_check_or_made_the_whole_of_it() {
    // Three `Spice3` benchmarks cost seventy-two percent of the run
    // half, so the main check skips them and a scheduled one measures
    // exactly them. One file names the set for both, and these are the
    // two readings of it: the check must count one model either way, and
    // the two must not be the same model.
    let (library, list) = two_examples_and_a_list("carved");
    let without = bin()
        .args([
            "library",
            "check",
            "--list",
            "--without",
            list.to_str().unwrap(),
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(without.status.success(), "{}", stderr(&without));
    let text = stdout(&without);
    assert!(
        text.contains("example models: 1, of which 1 flatten and 1 run"),
        "{text}"
    );
    assert!(text.contains("Lib.Examples.Cheap"), "{text}");
    assert!(!text.contains("Lib.Examples.Dear"), "{text}");

    let only_from = bin()
        .args([
            "library",
            "check",
            "--list",
            "--only-from",
            list.to_str().unwrap(),
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(only_from.status.success(), "{}", stderr(&only_from));
    let text = stdout(&only_from);
    assert!(
        text.contains("example models: 1, of which 1 flatten and 1 run"),
        "{text}"
    );
    assert!(text.contains("Lib.Examples.Dear"), "{text}");
    assert!(!text.contains("Lib.Examples.Cheap"), "{text}");
}

#[test]
fn the_carved_out_set_is_left_out_without_being_asked_for_and_asked_back_by_name() {
    // A key that can be forgotten belongs in the default: eleven
    // minutes went on three giants because the scripts passed
    // `--without` and the hand at the terminal did not. So a bare
    // check leaves out what `scripts/heavy_models.txt` names when that
    // file is visible from where the check is run, and `--with-heavy`
    // asks for them back.
    let library = TempDir::new("carved by default");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Cheap Real x(start = 1); equation der(x) = -x; end Cheap; \
         model Dear Real y(start = 1); equation der(y) = -y; end Dear; \
         end Examples; end Lib;",
    )
    .unwrap();
    let scripts = library.0.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(scripts.join("heavy_models.txt"), "Lib.Examples.Dear\n").unwrap();

    let bare = bin()
        .current_dir(&library.0)
        .args(["library", "check", "--list", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(bare.status.success(), "{}", stderr(&bare));
    let text = stdout(&bare);
    assert!(text.contains("Lib.Examples.Cheap"), "{text}");
    assert!(!text.contains("Lib.Examples.Dear"), "{text}");

    let asked_back = bin()
        .current_dir(&library.0)
        .args([
            "library",
            "check",
            "--list",
            "--with-heavy",
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(asked_back.status.success(), "{}", stderr(&asked_back));
    let text = stdout(&asked_back);
    assert!(text.contains("Lib.Examples.Cheap"), "{text}");
    assert!(text.contains("Lib.Examples.Dear"), "{text}");

    // Asked for by name, a carved-out model is said to be carved out,
    // not to be missing from the library.
    let named = bin()
        .current_dir(&library.0)
        .args([
            "library",
            "check",
            "--only",
            "Lib.Examples.Dear",
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!named.status.success());
    let text = stderr(&named);
    assert!(text.contains("carved-out set"), "{text}");
    assert!(text.contains("--with-heavy"), "{text}");
}

#[test]
fn a_check_that_cannot_see_the_carved_out_set_says_so() {
    // The exclusion hangs on the working directory, on purpose; what
    // was wrong is that a check run where the file is not in sight
    // measured the giants too without a word. It says so now, and
    // says nothing where the set was asked about either way.
    let library = TempDir::new("carved set out of sight");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Cheap Real x(start = 1); equation der(x) = -x; end Cheap; \
         end Examples; end Lib;",
    )
    .unwrap();

    let blind = bin()
        .current_dir(&library.0)
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(blind.status.success(), "{}", stderr(&blind));
    let text = stderr(&blind);
    assert!(text.contains("is NOT left out"), "{text}");
    assert!(text.contains("scripts/heavy_models.txt"), "{text}");

    let asked = bin()
        .current_dir(&library.0)
        .args([
            "library",
            "check",
            "--with-heavy",
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(asked.status.success(), "{}", stderr(&asked));
    assert!(
        !stderr(&asked).contains("NOT left out"),
        "{}",
        stderr(&asked)
    );
}

#[test]
fn a_damped_trial_is_counted_where_newton_cuts_its_step_and_nowhere_else() {
    // Newton on `atan(y) = 0.5` from `y = 10` overshoots into a place
    // where the residual is larger, and the line search cuts the step
    // back: each cut is a residual evaluated again and no Newton
    // iteration. A loop that never cuts counts none.
    let library = TempDir::new("damped trials");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Damp Real x(start = 0, fixed = true); Real y(start = 10); \
         equation der(x) = y; atan(y) = 0.5 + 0*x; end Damp; \
         model Plain Real x(start = 2, fixed = true); \
         equation der(x) = -(x - 1); end Plain; \
         end Examples; end Lib;",
    )
    .unwrap();
    let damped = |model: &str| -> u64 {
        let out = bin()
            .args([
                "library",
                "check",
                library.0.to_str().unwrap(),
                "--only",
                model,
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        let text = stdout(&out);
        assert!(text.contains("of which 1 flatten and 1 run"), "{text}");
        let line = text.lines().find(|l| l.starts_with("work:")).unwrap();
        line.strip_suffix(" damped")
            .and_then(|l| l.rsplit(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no damped count on: {line}"))
    };
    assert!(damped("Lib.Examples.Damp") > 0);
    assert_eq!(damped("Lib.Examples.Plain"), 0);
}

#[test]
fn the_jacobians_of_a_named_set_are_counted_on_a_line_of_their_own() {
    // Two solenoids build 0, 124 or 2812 Jacobians depending on the
    // difference step the run happened to take, and summed with every
    // other model they owned the band the count is held to. They are
    // run and counted as before, apart from the rest: the models still
    // run, the Jacobians move from one number to the other, and their
    // sum stays what it was. A stiff state is what makes a run build a
    // Jacobian at all.
    let library = TempDir::new("loose jacobians");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Loop Real x(start = 2, fixed = true); \
         equation der(x) = -1e5*(x - 1); end Loop; \
         model Other Real x(start = 2, fixed = true); \
         equation der(x) = -1e5*(x - 1); end Other; \
         end Examples; end Lib;",
    )
    .unwrap();
    let count = |text: &str, word: &str| -> u64 {
        let line = text
            .lines()
            .find(|line| line.starts_with("work:"))
            .unwrap_or_else(|| panic!("no work line: {text}"));
        line.split([',', ';'])
            .find_map(|part| {
                part.trim()
                    .strip_suffix(word)?
                    .trim()
                    .split(' ')
                    .next_back()?
                    .parse()
                    .ok()
            })
            .unwrap_or_else(|| panic!("no `{word}` on: {line}"))
    };
    let check = || {
        let out = bin()
            .current_dir(&library.0)
            .args(["library", "check", library.0.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        stdout(&out)
    };
    let together = check();
    assert!(
        together.contains("of which 2 flatten and 2 run"),
        "{together}"
    );
    let all = count(&together, "jacobians");
    assert_eq!(count(&together, "jacobians apart"), 0, "{together}");
    assert!(all > 0, "{together}");

    let scripts = library.0.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(
        scripts.join("loose_jacobians.txt"),
        "# a note\nLib.Examples.Loop\n",
    )
    .unwrap();
    let apart = check();
    assert!(apart.contains("of which 2 flatten and 2 run"), "{apart}");
    let rest = count(&apart, "jacobians");
    let loose = count(&apart, "jacobians apart");
    assert!(rest > 0 && loose > 0, "{apart}");
    assert_eq!(rest + loose, all, "{apart}");

    // And by name, for the pair whose totals moved and whose lists
    // did not say who moved them.
    let out = bin()
        .current_dir(&library.0)
        .env("OXIDELICA_WORK_EACH", "1")
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    let text = stdout(&out);
    for model in ["Lib.Examples.Loop", "Lib.Examples.Other"] {
        let line = text
            .lines()
            .find(|line| line.starts_with(&format!("  work  {model} ")))
            .unwrap_or_else(|| panic!("{text}"));
        // The fields the floor script reads by position: points, newton
        // and jacobians, then the two halves' milliseconds.
        let fields: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(fields.len(), 14, "{line}");
        assert_eq!(
            (fields[3], fields[5], fields[7]),
            ("points", "newton", "jacobians"),
            "{line}"
        );
        assert_eq!(
            (fields[9], fields[10], fields[12], fields[13]),
            ("ms", "flattening", "ms", "running"),
            "{line}"
        );
        let flattening: f64 = fields[8].parse().expect("milliseconds");
        let running: f64 = fields[11].parse().expect("milliseconds");
        assert!(flattening > 0.0 && running > 0.0, "{line}");
    }
}

#[test]
fn the_set_a_check_would_read_is_named_and_two_lists_are_taken_together() {
    // The library job is cut into passes, and a guard compares the sets
    // they read by name. `--models` is how a pass says its set without
    // reading it, and the main pass leaves out two lists at once, so a
    // second `--without` must count as much as the first.
    let (library, list) = two_examples_and_a_list("models");
    let models = |extra: &[&str]| {
        let mut args = vec!["library", "check", "--models"];
        args.extend_from_slice(extra);
        args.push(library.0.to_str().unwrap());
        let out = bin().args(&args).output().unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        stdout(&out)
            .lines()
            .filter_map(|line| line.strip_prefix("  model  "))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        models(&["--with-heavy"]),
        ["Lib.Examples.Cheap", "Lib.Examples.Dear"]
    );
    let dear = list.to_str().unwrap();
    assert_eq!(models(&["--only-from", dear]), ["Lib.Examples.Dear"]);
    assert_eq!(models(&["--without", dear]), ["Lib.Examples.Cheap"]);
    let cheap = list.with_file_name("cheap.txt");
    std::fs::write(&cheap, "Lib.Examples.Cheap\n").unwrap();
    assert_eq!(
        models(&["--without", dear, "--without", cheap.to_str().unwrap()]),
        Vec::<String>::new()
    );
}

#[test]
fn a_list_of_models_that_cannot_be_read_is_a_refusal_and_not_an_empty_set() {
    // Read as empty, `--without` measures the giant it was meant to
    // carve out and `--only-from` measures nothing while holding its
    // floors against zero. Both are a measurement that lies, which is
    // the failure this project has been bitten by before, so a missing
    // file, a file naming nothing, and a name no model answers to each
    // say so instead.
    let (library, list) = two_examples_and_a_list("bad list");
    let missing = list.with_file_name("nowhere.txt");
    for flag in ["--without", "--only-from"] {
        let out = bin()
            .args([
                "library",
                "check",
                flag,
                missing.to_str().unwrap(),
                library.0.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{flag}: {}", stdout(&out));
        assert!(
            stderr(&out).contains("cannot read the list of models"),
            "{flag}: {}",
            stderr(&out)
        );
    }
    let comments = list.with_file_name("comments.txt");
    std::fs::write(&comments, "# nothing but a note\n\n").unwrap();
    let out = bin()
        .args([
            "library",
            "check",
            "--without",
            comments.to_str().unwrap(),
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(stderr(&out).contains("names none"), "{}", stderr(&out));

    let absent = list.with_file_name("absent.txt");
    std::fs::write(&absent, "Lib.Examples.NoSuchModel\n").unwrap();
    let out = bin()
        .args([
            "library",
            "check",
            "--only-from",
            absent.to_str().unwrap(),
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("is in this library"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn checking_nothing_says_so() {
    let empty = TempDir::new("empty");
    let out = bin()
        .args(["library", "check", empty.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no Modelica files"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn adding_a_library_that_is_already_there_is_refused() {
    let home = TempDir::new("home");
    let already = home.0.join("oxidelica/libraries/Modelica");
    std::fs::create_dir_all(&already).unwrap();
    let out = bin()
        .args(["library", "add", "modelica"])
        .env("XDG_DATA_HOME", &home.0)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("already there"), "{}", stderr(&out));
}

#[test]
fn the_libraries_in_view_are_listed() {
    let library = TempDir::new("list");
    std::fs::write(library.0.join("Tiny.mo"), "package Tiny end Tiny;").unwrap();
    let out = bin()
        .args(["library", "list"])
        .env("OXIDELICA_LIB", &library.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("1 file(s)"), "{}", stdout(&out));

    // An unknown word after `library` prints the usage.
    let out = bin().args(["library", "frobnicate"]).output().unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Usage:"));
}

#[test]
fn a_library_is_fetched_into_the_place_the_search_looks() {
    // A local repository stands in for a remote one: the fetching is
    // `git clone`, and git does not care which of the two it is.
    let source = TempDir::new("repo");
    std::fs::write(
        source.0.join("Tiny.mo"),
        "package Tiny model Run Real x(start = 1); equation der(x) = -x; end Run; end Tiny;",
    )
    .unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(args)
            .current_dir(&source.0)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {}", stderr(&done));
    };
    git(&["-c", "init.defaultBranch=main", "init", "-q"]);
    git(&["add", "Tiny.mo"]);
    git(&["commit", "-qm", "a library"]);

    let home = TempDir::new("home-add");
    let out = bin()
        .args([
            "library",
            "add",
            source.0.to_str().unwrap(),
            "--version",
            "main",
            "--as",
            "Tiny",
        ])
        .env("XDG_DATA_HOME", &home.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(home.0.join("oxidelica/libraries/Tiny/Tiny.mo").exists());

    // And a model that uses it now finds it without being told where.
    let model = TempFile::new("uses-tiny.mo", "model M Tiny.Run r; end M;");
    let out = bin()
        .args(["parse", model.path()])
        .env("XDG_DATA_HOME", &home.0)
        .env_remove("OXIDELICA_LIB")
        .env_remove("MODELICAPATH")
        .current_dir(&home.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("r.x"), "{}", stdout(&out));

    // A version that is not there is a failure of the fetching, said
    // as one.
    let again = TempDir::new("home-again");
    let out = bin()
        .args([
            "library",
            "add",
            "anything",
            "--from",
            source.0.to_str().unwrap(),
            "--version",
            "no-such-tag",
        ])
        .env("XDG_DATA_HOME", &again.0)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("could not fetch"), "{}", stderr(&out));
}

#[test]
fn adding_a_library_reads_its_flags() {
    // A flag nobody knows, and one with nothing after it.
    let out = bin()
        .args(["library", "add", "x", "--wat"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("unknown flag"), "{}", stderr(&out));
    let out = bin()
        .args(["library", "add", "x", "--version"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("requires a value"),
        "{}",
        stderr(&out)
    );

    // With no name given, the last part of the URL is the library's.
    let home = TempDir::new("home-named");
    let out = bin()
        .args(["library", "add", "https://example.invalid/Tiny.git"])
        .env("XDG_DATA_HOME", &home.0)
        .output()
        .unwrap();
    assert!(!out.status.success());
    // The last part of the URL is the name, and the name is the last
    // part of where it goes - said without spelling a separator, which
    // is not the same character everywhere.
    let said = stdout(&out) + &stderr(&out);
    let line = said
        .lines()
        .find(|line| line.starts_with("fetching"))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(line.trim_end().ends_with("Tiny"), "{line}");
}

#[test]
fn checking_a_library_ranks_what_it_could_not_read() {
    // More kinds of trouble than the report prints, so the tail is
    // counted rather than dropped in silence.
    let library = TempDir::new("many");
    for (index, source) in [
        "model A Real x @ 1; end A;",
        "model B Real x; equation x = ; end B;",
        "model C Real x[; end C;",
        "model D Real x; equation x = 1 end D;",
        "model E Real x; equation x = 1; end Z;",
        "package F model G Real x; end H; end F;",
        "model I Real x(unit = 3); end I;",
        "model J Real x; algorithm x = 1; end J;",
        "model K import L.{A B}; end K;",
        "model L Real x; equation assert(x > 0, 1); end L;",
        "model N Real x(start = 1 fixed = true); end N;",
        "model O connector Pin end Q; end O;",
    ]
    .iter()
    .enumerate()
    {
        std::fs::write(library.0.join(format!("B{index}.mo")), source).unwrap();
    }
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("0 read, 12 not read"), "{text}");
    assert!(text.contains("more kind(s)"), "{text}");
}

#[test]
fn checking_with_no_directory_reads_what_is_in_view() {
    // No directory named: the library the search already finds. What
    // is in view is whatever the environment says, so the test says
    // it - a tiny library of its own. Left to find the real standard
    // library, this read four thousand models in a debug build and
    // took longer than everything else in the suite together, which
    // is a measurement of the machine rather than of the search.
    let in_view = TempDir::new("in-view");
    std::fs::write(
        in_view.0.join("Tiny.mo"),
        "package Tiny package Examples \
         model One Real x(start = 1); equation der(x) = -x; end One; \
         end Examples; end Tiny;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check"])
        .env("OXIDELICA_LIB", in_view.0.to_str().unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("files:"), "{}", stdout(&out));
    // And a library with nothing in view is a refusal in a moment,
    // not a search that wanders off into whatever is installed.
    let empty = TempDir::new("nothing-in-view");
    let out = bin()
        .args(["library", "check"])
        .env("OXIDELICA_LIB", empty.0.to_str().unwrap())
        .env("MODELICAPATH", empty.0.to_str().unwrap())
        .env("XDG_DATA_HOME", empty.0.join("no-libraries"))
        .env("HOME", empty.0.join("no-home"))
        .output()
        .unwrap();
    assert!(
        !out.status.success() && stderr(&out).contains("no Modelica files"),
        "an empty view reads nothing: {} {}",
        stdout(&out),
        stderr(&out)
    );

    // An example that will not flatten is counted and its reason
    // ranked alongside the rest.
    let library = TempDir::new("examples");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Good Real x(start = 1); equation der(x) = -x; end Good; \
         model Bad Missing m; Real x; equation x = m.k; end Bad; \
         end Examples; end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("2, of which 1 flatten"), "{text}");
    assert!(text.contains("unknown type `Missing`"), "{text}");

    // What the report says about time. The two halves are counted
    // apart because a model refused early costs almost nothing and one
    // that goes all the way is dear, so a total divided by every model
    // says nothing about which of the two moved. The dearest models
    // are named on request, since a total also cannot say whether the
    // cost is spread over hundreds or sits in five.
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .env("OXIDELICA_DEAREST", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("of which built"), "{text}");
    assert!(text.contains("refused"), "{text}");
    assert!(text.contains("dearest"), "{text}");
    assert!(text.contains("Lib.Examples."), "{text}");

    // `--slow N` asks the same of both halves, and takes its count
    // from the argument. The flag is written before the directory
    // here on purpose: the count is an argument without dashes, and
    // reading "the first thing without dashes" as the library made
    // the check answer about a library called `20`.
    let out = bin()
        .args([
            "library",
            "check",
            "--slow",
            "1",
            library.0.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("2, of which 1 flatten"), "{text}");
    assert!(text.contains("slowest run"), "{text}");
    assert_eq!(
        text.lines().filter(|l| l.contains("dearest")).count(),
        1,
        "one dearest asked for, one printed: {text}"
    );
    assert!(text.contains("Lib.Examples.Good"), "{text}");
}

#[test]
fn with_no_home_there_is_nowhere_to_keep_a_library() {
    let out = bin()
        .args(["library", "add", "modelica"])
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no home directory"),
        "{}",
        stderr(&out)
    );
}

/// A refusal can be asked where it was made.
///
/// The message says what was wrong with the model but not which of the
/// places that raise it did; a debugger answers that and little else
/// here, so the run answers it instead when asked.
#[test]
fn a_refusal_can_be_asked_where_it_was_made() {
    let file = TempFile::new(
        "where.mo",
        "model M parameter Real a = nowhere; Real x; equation x = a; end M;",
    );
    let quiet = bin().arg("why").arg(file.path()).arg("a").output().unwrap();
    let quiet = stdout(&quiet) + &stderr(&quiet);
    assert!(quiet.contains("`nowhere`"), "{quiet}");
    assert!(!quiet.contains(".rs:"), "unasked-for place: {quiet}");

    let loud = bin()
        .env("OXIDELICA_WHERE", "1")
        .arg("why")
        .arg(file.path())
        .arg("a")
        .output()
        .unwrap();
    let loud = stdout(&loud) + &stderr(&loud);
    assert!(loud.contains("`nowhere`"), "{loud}");
    // The place is the file the refusal is raised in, so it follows that
    // code when the code is moved. This named `compile.rs` until the
    // evaluation of parameters was carried into a module of its own. The
    // path is the one the compiler was given, so Windows writes it with
    // backslashes, and the separators are made one before it is asked for.
    assert!(
        loud.replace('\\', "/").contains("params/evaluate.rs:"),
        "no place given: {loud}"
    );
}

/// A refusal of the unit judge answers the same switch. The judge words
/// several of its mismatches alike, so which place spoke was read off
/// the source by hand; and without the switch the text stays as it was,
/// because the census counts refusals by their words.
#[test]
fn a_unit_refusal_can_be_asked_where_it_was_made() {
    let file = TempFile::new(
        "unitwhere.mo",
        "model U type L = Real(unit = \"m\"); type Tm = Real(unit = \"s\"); \
         parameter L l = 1; Tm t; equation t = l; end U;",
    );
    let quiet = bin().arg("simulate").arg(file.path()).output().unwrap();
    let quiet = stdout(&quiet) + &stderr(&quiet);
    assert!(quiet.contains("unit mismatch in `t = l`"), "{quiet}");
    assert!(!quiet.contains(".rs:"), "unasked-for place: {quiet}");

    let loud = bin()
        .env("OXIDELICA_WHERE", "1")
        .arg("simulate")
        .arg(file.path())
        .output()
        .unwrap();
    let loud = stdout(&loud) + &stderr(&loud);
    assert!(loud.contains("unit mismatch in `t = l`"), "{loud}");
    assert!(
        loud.replace('\\', "/")
            .contains("oxidelica-parser/src/check.rs:"),
        "no place given: {loud}"
    );
}

/// `--refused` names each model that did not flatten with what stopped
/// it. A count of a kind says how many models stand at a barrier, not
/// how many a fix would release: behind one barrier there is usually
/// another, and only the names say which model is where.
#[test]
fn the_models_that_were_refused_are_named_one_by_one() {
    let library = TempDir::new("refused");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Works Real x(start = 1); equation der(x) = -x; end Works; \
         model Broken Real v[2]; Real y; equation v = {1, 2}; y = v[7]; end Broken; \
         end Examples; end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap(), "--refused"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    // The one that could not be flattened is named, with its reason.
    assert!(text.contains("refused  Lib.Examples.Broken"), "{text}");
    // The one that flattened is not among them.
    assert!(!text.contains("refused  Lib.Examples.Works"), "{text}");
}

/// A line of `--refused` marks a class that is not written to be run
/// on its own, so that a queue read from the register does not take a
/// part for work. The reason after the tab is untouched.
#[test]
fn a_refused_part_is_marked_as_one() {
    let library = TempDir::new("refused-part");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Run Real v[2]; Real y; equation v = {1, 2}; y = v[7]; \
         annotation(experiment(StopTime = 1)); end Run; \
         model Part Real v[2]; Real y; equation v = {1, 2}; y = v[7]; end Part; \
         end Examples; end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap(), "--refused"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("refused  Lib.Examples.Part (part)\t"),
        "{text}"
    );
    assert!(text.contains("refused  Lib.Examples.Run\t"), "{text}");
}

/// Reading a library takes minutes, so it says how far along it is.
/// The count goes to standard error, where it disturbs nothing that
/// reads the report, and `OXIDELICA_QUIET` stops it for a caller that
/// wants the report and no company.
#[test]
fn a_library_check_says_how_far_along_it_is() {
    let library = TempDir::new("progress");
    for n in 0..25 {
        std::fs::write(
            library.0.join(format!("P{n}.mo")),
            format!(
                "package P{n} package Examples model Run Real x(start = 1); \
                 equation der(x) = -x; end Run; end Examples; end P{n};"
            ),
        )
        .unwrap();
    }
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stderr(&out);
    // Both halves of the work say where they are: the files and then
    // the models.
    assert!(said.contains("of 25 files"), "{said}");
    assert!(said.contains("of 25 models"), "{said}");
    // The report itself is untouched by it.
    let text = stdout(&out);
    assert!(text.contains("25 read, 0 not read"), "{text}");
    assert!(!text.contains("so far"), "the report stays clean: {text}");

    // Asked for quiet, it says nothing at all.
    let hushed = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .env("OXIDELICA_QUIET", "1")
        .output()
        .unwrap();
    assert!(!stderr(&hushed).contains("so far"), "{}", stderr(&hushed));
    assert!(stdout(&hushed).contains("25 read"), "{}", stdout(&hushed));
}

/// The check says what the work cost, by the half it was spent on and
/// per model that reached that half. The total alone cannot tell more
/// models passing - which is what makes it longer, since the ones that
/// newly pass are the dear ones - from the same work grown slower.
#[test]
fn a_library_check_says_what_the_work_cost() {
    let library = TempDir::new("cost");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Works Real x(start = 1); equation der(x) = -x; end Works; \
         model Broken Real v[2]; Real y; equation v = {1, 2}; y = v[7]; end Broken; \
         end Examples; end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check", library.0.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    // Both halves are counted, each against the models that reached
    // it: two were flattened, one of them ran.
    assert!(text.contains("time: flattening"), "{text}");
    assert!(text.contains("over 2 models"), "{text}");
    assert!(text.contains("running"), "{text}");
    assert!(text.contains("ms each"), "{text}");
}

/// A model that falls over is one line of the register, not the death
/// of the measurement.
#[test]
fn a_model_that_panics_is_a_line_of_the_register() {
    let root = std::env::temp_dir().join(format!("oxidelica-panic-net-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("Lib.mo"),
        "package Lib package Examples \
         model First Real x(start = 1); equation der(x) = -x; end First; \
         model Second Real y(start = 2); equation der(y) = -y; end Second; \
         end Examples; end Lib;",
    )
    .unwrap();
    let out = bin()
        .args(["library", "check"])
        .arg(&root)
        .arg("--refused")
        .env("OXIDELICA_LIB", &root)
        .env("OXIDELICA_QUIET", "1")
        // Fall over on the first of the two.
        .env("OXIDELICA_PANIC_ON", "Lib.Examples.First")
        .output()
        .expect("the check runs");
    let said = stdout(&out) + &stderr(&out);
    let _ = std::fs::remove_dir_all(&root);
    // The one that panicked is named, with what it said...
    assert!(
        said.contains("panicked: asked to fall over on `Lib.Examples.First`"),
        "the panic is not in the register: {said}"
    );
    // ...and the other one was still measured, which is the whole
    // point: one bad model used to cost every answer beside it.
    assert!(
        said.contains("of which 1 flatten"),
        "the rest of the library was lost with it: {said}"
    );
}

/// Flattening holds what it gathers against a ceiling on nodes, and
/// says so in terms a reader can act on.
///
/// The pass guards recursion and a loop and guarded nothing at all
/// over volume, which makes every measurement over it a wager on
/// which models happen to be in the corpus: one model expanding
/// without end takes the machine, and the next change that lets new
/// models reach that phase is what lays the wager rather than the one
/// that built it.
///
/// The ceiling is four times the corpus maximum, so nothing that
/// reads today comes near it; the test reaches the refusal by lowering
/// it instead, which is also the check that it is measured along the
/// way rather than at the end. A ceiling looked at only when
/// flattening finishes is a door the wedged model never opens, and a
/// model far under the real ceiling would still pass such a check.
/// The refusal must name the class and the count, because otherwise a
/// model stopped for size and a model stopped for anything else read
/// alike.
#[test]
fn flattening_stops_a_model_that_grows_past_its_ceiling() {
    let file = TempFile::new(
        "big.mo",
        "model Inner Real a; Real b; Real c; equation \
         a = 1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10; \
         b = a + a + a + a + a + a + a + a + a + a; \
         c = b + b + b + b + b + b + b + b + b + b; end Inner; \
         model M Inner one; Inner two; Inner three; end M;",
    );
    // Under a ceiling it cannot reach, the model flattens and runs.
    let roomy = bin()
        .env("OXIDELICA_MAX_NODES", "100000")
        .arg("simulate")
        .arg(file.path())
        .output()
        .unwrap();
    assert!(roomy.status.success(), "{}", stderr(&roomy));

    // Under one it passes, it is refused - and the refusal says which
    // class was being built and how many nodes had been gathered.
    let tight = bin()
        .env("OXIDELICA_MAX_NODES", "10")
        .arg("simulate")
        .arg(file.path())
        .output()
        .unwrap();
    let text = stdout(&tight) + &stderr(&tight);
    assert!(text.contains("grew past 10 nodes"), "{text}");
    assert!(text.contains("nodes of equations"), "{text}");
}

/// Index reduction can be asked which state each constraint spent, and
/// which states an earlier reduction had already spent on the way.
///
/// The reach that picks a victim stops without a word at a name some
/// earlier reduction demoted, so a constraint reaching nothing prints
/// an empty set whether it never reached a state at all or whether
/// every state it could have reached is gone. The probe separates the
/// two by recording the spent names as credits, and it changes no
/// choice: the walk it adds feeds nothing but the printing.
#[test]
fn index_reduction_can_be_asked_what_it_spent() {
    let file = TempFile::new(
        "spent.mo",
        "model M Real x(start = 1); Real vx; Real f1; Real y; Real vy; Real f2; \
         equation der(x) = vx; der(vx) = f1 + 1; der(y) = vy; der(vy) = f2; \
         f1 + f2 = 0; y = x * x; end M;",
    );
    let quiet = bin()
        .args(["simulate", file.path(), "--stop", "0.1"])
        .output()
        .unwrap();
    let quiet = stdout(&quiet) + &stderr(&quiet);
    assert!(
        !quiet.contains("victim-probe"),
        "unasked-for print: {quiet}"
    );

    let loud = bin()
        .env("OXIDELICA_VICTIM_PROBE", "1")
        .args(["simulate", file.path(), "--stop", "0.1"])
        .output()
        .unwrap();
    let loud = stdout(&loud) + &stderr(&loud);
    // The reduction number comes from the instrument, not from counting
    // the lines, and the victim of each is named.
    assert!(loud.contains("victim-probe: reduction 1"), "{loud}");
    assert!(loud.contains("victim-probe: reduction 2"), "{loud}");
    assert!(loud.contains("victim: x"), "{loud}");
    // The raw reach carries the sensitivity each candidate was weighed
    // by, so a singleton reach and a reach with an alternative in it
    // can be told apart.
    assert!(loud.contains("(\"x\", 2.0)"), "{loud}");
    // The second reduction reaches `x` only through a name the first
    // one spent, and that is what the fifth arm records.
    assert!(loud.contains("spent: [\"x\"]"), "{loud}");
}

/// The value of column `name` on the first row of a CSV.
fn first_row(csv: &str, name: &str) -> f64 {
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let row: Vec<&str> = lines.next().unwrap().split(',').collect();
    let at = header.iter().position(|column| *column == name).unwrap();
    row[at].parse().unwrap()
}

/// A `for` in an `if` branch only the run can choose.
///
/// How many equations the loop makes is known before the run - its
/// range is a number the compiler has - so the branch holds a known
/// count and the `if` is as balanced as one written out by hand. The
/// else-branch below is the one taken, so what `r` comes to is what
/// the loop wrote, which is what is checked rather than that the model
/// flattened. `OXIDELICA_NO_LOOP_IN_BRANCH` gives back the refusal, so
/// the same binary shows both sides.
#[test]
fn a_loop_in_a_branch_the_run_chooses_is_written_out_into_it() {
    let file = TempFile::new(
        "loop_in_branch.mo",
        "model M Boolean ideal; Real r[3]; Real x; \
         equation ideal = time < -1; \
         if ideal then r = {1, 1, 1}; else for i in 1:size(r, 1) loop r[i] = 2 * i; end for; \
         end if; x = r[1] + r[2] + r[3]; end M;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_LOOP_IN_BRANCH", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(first_row(&stdout(&out), "x"), 12.0);
    assert_eq!(first_row(&stdout(&out), "r[3]"), 6.0);
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("a `for` equation in `M` sits in an `if` branch"),
        "{}",
        stderr(&refused)
    );
}

/// A flag a function works out inside a loop is still a flag.
///
/// `result := false` under an `if` in a `while` comes out of the
/// merge as a choice between truths, and folded to the number 0 it
/// reached the model as `b = 0` - a Boolean against an Integer. The
/// search here finds a difference, so `b` is false.
/// `OXIDELICA_NO_BOOL_FOLD` folds it to a number as before and gives
/// back the refusal.
#[test]
fn a_flag_settled_inside_a_loop_stays_a_flag() {
    let file = TempFile::new(
        "flag_in_loop.mo",
        "model M function h input Real a; output Boolean result; \
         protected Integer i = 1; algorithm result := true; \
         while i <= 2 loop if a > 0 then result := false; end if; i := i + 1; end while; \
         end h; Boolean b; Boolean c; Real x; \
         equation b = h(1); c = h(-1); x = if b then 1 else 2; end M;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_BOOL_FOLD", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(first_row(&stdout(&out), "b"), 0.0);
    assert_eq!(first_row(&stdout(&out), "c"), 1.0);
    assert_eq!(first_row(&stdout(&out), "x"), 2.0);
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("Boolean against Integer"),
        "{}",
        stderr(&refused)
    );
}

/// A model's own `output` is not the source of the set it stands in.
///
/// An input of the model joined straight to an output of it is the
/// smallest alias set that reads two ways, both members being causal.
/// Seen from inside, a value handed down from above is a source and the
/// model's own output is where a value leaves, so `u` states the set and
/// stands at its own declared start: both names come out at 3. Taken the
/// other way round, the output is the source, `u` is equated to it, and
/// nothing gives either of them a value - the refusal a generic adder
/// wiring its `a[i]` straight on to its `s[i]` met.
/// `OXIDELICA_TOP_OUTPUT_AS_SOURCE` brings that reading back, so the
/// same binary shows both sides.
///
/// Written because the switch had no witness at all. It was born on
/// 2026-10-21, no test named it, and all forty examples answered the
/// same with it set as without - so a road back that had stopped
/// working would have read exactly like one that still worked, and the
/// only instrument that could tell them apart was the corpus.
#[test]
fn the_models_own_output_is_not_the_source_of_its_set() {
    let file = TempFile::new(
        "input_to_own_output.mo",
        "package P connector In = input Real; connector Out = output Real; \
         model Test In u(start = 3); Out y; equation connect(u, y); end Test; end P;",
    );
    let run = |back: bool| {
        let mut command = bin();
        if back {
            command.env("OXIDELICA_TOP_OUTPUT_AS_SOURCE", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(first_row(&stdout(&out), "u"), 3.0);
    assert_eq!(first_row(&stdout(&out), "y"), 3.0);
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("1 algebraic equation(s) for 2 unknown(s)"),
        "{}",
        stderr(&refused)
    );
}

/// A mode is not chosen on a zero nobody wrote.
///
/// `h = h2` is an alias written with the unwritten name on the right.
/// Read only left to right, the start of the modes handed `h2` the
/// zero it started at rather than the 9 its other side holds, so
/// `x >= h2` held at x = 1 and `y` came out 1 where 2 is right - the
/// same model with `h2 = 9` written directly gives 2.
/// `OXIDELICA_NO_MODE_ALIASES` keeps the old reading, whose rows at
/// t = 0 and t = 0.001 say 1 before the first event puts it right.
#[test]
fn a_mode_reads_an_alias_from_either_side() {
    let file = TempFile::new(
        "mode_alias.mo",
        "model A1 Real h; Real h2; Real x(start = 1, fixed = true); Real y; \
         Boolean above; equation h = 9; h = h2; above = x >= h2; der(x) = 0; \
         if above then y = 1; else y = 2; end if; end A1;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_MODE_ALIASES", "1");
        }
        let out = command
            .args(["simulate", file.path(), "--stop", "0.002", "--dt", "0.001"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        let csv = stdout(&out);
        let mut lines = csv.lines();
        let header: Vec<&str> = lines.next().unwrap().split(',').collect();
        let at = header.iter().position(|column| *column == "y").unwrap();
        lines
            .take_while(|line| line.contains(','))
            .map(|line| line.split(',').nth(at).unwrap().parse::<f64>().unwrap())
            .collect::<Vec<f64>>()
    };
    assert_eq!(run(false), vec![2.0, 2.0, 2.0]);
    assert_eq!(run(true), vec![1.0, 1.0, 2.0, 2.0]);
}

/// The value of `name` in the last row the run wrote at `time`.
fn at_time(csv: &str, name: &str, time: f64) -> f64 {
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let at = header.iter().position(|column| *column == name).unwrap();
    lines
        .map(|line| line.split(',').collect::<Vec<&str>>())
        .rfind(|row| (row[0].parse::<f64>().unwrap() - time).abs() < 1e-9)
        .map(|row| row[at].parse().unwrap())
        .unwrap()
}

/// A `for` left by a `break` only the run can decide.
///
/// The loop unrolls, its range being a number, and a flag remembers
/// where it was left: every later round is written as a choice between
/// what it assigns and what stands. `m` counts the ticks, so the loop
/// runs `m` rounds of three - worked out by hand, `total` is 10, then
/// 10 + 20, then 10 + 20 + 30. `OXIDELICA_NO_LOOP_EXIT` gives back the
/// refusal, so the same binary shows both sides.
#[test]
fn a_loop_left_on_a_condition_the_run_decides_is_written_out_with_a_flag() {
    let file = TempFile::new(
        "loop_exit.mo",
        "model B discrete Integer m(start = 0); Integer y[3]; Integer total; \
         equation when sample(0, 1) then m = pre(m) + 1; end when; \
         algorithm for i in 1:3 loop y[i] := 0; end for; total := 0; \
         for i in 1:3 loop if i > m then break; end if; \
         y[i] := 10 * i; total := total + y[i]; end for; end B;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_LOOP_EXIT", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "2.5", "--dt", "0.5"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert_eq!(at_time(&csv, "total", 0.5), 10.0);
    assert_eq!(at_time(&csv, "total", 1.5), 30.0);
    assert_eq!(at_time(&csv, "total", 2.5), 60.0);
    assert_eq!(at_time(&csv, "y[3]", 1.5), 0.0);
    assert_eq!(at_time(&csv, "y[3]", 2.5), 30.0);
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("needs a condition the compiler can decide"),
        "{}",
        stderr(&refused)
    );
}

/// A register written the way `Digital.Registers.DFFR` is written: a
/// loop over a discrete array under `if change(...)`, left early on a
/// bit the run decides. An element the section does not write on an
/// event keeps what it held, `pre` of itself - the start of its type
/// would have the register forget its contents. Worked out by hand:
/// at the first tick `d` is {1, 0, 1}, so only `ns[1]` takes 11; at
/// the second it is {0, 1, 1} and the loop is left at once, so 11
/// stays; at the third `ns[1]` takes 31. `ns[3]` is never reached.
#[test]
fn a_register_left_early_keeps_what_it_held() {
    let file = TempFile::new(
        "register_exit.mo",
        "model R discrete Integer k(start = 0); Integer d[3]; \
         Integer ns[3](each start = 0); Integer held[3]; \
         equation when sample(0, 1) then k = pre(k) + 1; end when; \
         d = {mod(k, 2), mod(k + 1, 2), 1}; \
         algorithm if change(k) then for i in 1:3 loop \
         if d[i] == 0 then break; end if; ns[i] := 10 * k + i; end for; end if; \
         held := ns; end R;",
    );
    let out = bin()
        .args(["simulate", file.path(), "--stop", "2.5", "--dt", "0.5"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert_eq!(at_time(&csv, "held[1]", 0.5), 11.0);
    assert_eq!(at_time(&csv, "held[1]", 1.5), 11.0);
    assert_eq!(at_time(&csv, "held[1]", 2.5), 31.0);
    assert_eq!(at_time(&csv, "held[2]", 2.5), 0.0);
    assert_eq!(at_time(&csv, "held[3]", 2.5), 0.0);
}

/// A start a medium gives its type where it extends the interface.
///
/// `extends Base(H(start = h_default), h_default = 420e3)` is how
/// every medium says where its enthalpy starts, and the name in it is
/// the medium's own constant. Neither half was read: the variable fell
/// to the nominal of the interface's type, and with two roots on offer
/// the nominal's sign chose the wrong one. Read in the medium, the
/// start is `4.2e5` and the root found is the positive one.
/// `OXIDELICA_NO_TYPE_START_MOD=1` gives back the old reading, so the
/// same binary shows both sides.
#[test]
fn a_start_a_package_gives_its_type_reaches_the_variable() {
    let file = TempFile::new(
        "type_start.mo",
        "package VG partial package Base constant Real h_default = -1; \
         type H = Real(nominal = -1e6); end Base; \
         package Med extends Base(H(start = h_default), h_default = 420e3); end Med; \
         model Test Med.H h; Real x(start = 1); \
         equation h * h = 420e3 * 420e3 + x * 0; der(x) = -x; end Test; end VG;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_TYPE_START_MOD", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0.1", "--dt", "0.05"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!((first_row(&stdout(&out), "h") - 420e3).abs() < 1e-3);
    let old = run(true);
    assert!(old.status.success(), "{}", stderr(&old));
    assert!((first_row(&stdout(&old), "h") + 420e3).abs() < 1e-3);
}

/// The start a medium gives its type goes to the unknowns nothing else
/// places, and not to a variable whose own equation says what it is.
///
/// `h_v = dewEnthalpy(sat)` in the drum boiler is a vapour's enthalpy,
/// and the medium's type start is a liquid's. Handed that start, the
/// initialization went to another root and never left the first
/// instant. Here `h_v` is bound by its declaration and the start of
/// the type chooses between the two roots of the loop it stands in:
/// it keeps the reading it had before the type start was read, while
/// `h_l`, which nothing defines, takes the medium's word.
/// `OXIDELICA_TYPE_START_TO_DEFINED=1` hands the start to everybody,
/// so the same binary shows both sides.
#[test]
fn a_type_start_is_not_given_to_a_variable_its_own_equation_defines() {
    let file = TempFile::new(
        "type_start_defined.mo",
        "package VH partial package Base constant Real h_default = -1; \
         type H = Real(nominal = -1e6); end Base; \
         package Med extends Base(H(start = h_default), h_default = 420e3); end Med; \
         model Test Med.H h_l; Med.H h_v = 420e3 * y; Real y; Real x(start = 1); \
         equation h_l * h_l = 420e3 * 420e3 + x * 0; y * h_v = 420e3 + x * 0; \
         der(x) = -x; end Test; end VH;",
    );
    let run = |to_defined: bool| {
        let mut command = bin();
        if to_defined {
            command.env("OXIDELICA_TYPE_START_TO_DEFINED", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0.1", "--dt", "0.05"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert!((first_row(&csv, "h_l") - 420e3).abs() < 1e-3);
    assert!((first_row(&csv, "h_v") + 420e3).abs() < 1e-3);
    let wide = run(true);
    assert!(wide.status.success(), "{}", stderr(&wide));
    assert!((first_row(&stdout(&wide), "h_v") - 420e3).abs() < 1e-3);
}

/// An Integer its own equation defines starts where the equation says.
///
/// The dynamic pipe's `phase` is declared `start = 1` and defined as 2
/// by its own equation at 100 bar and 2000 kJ/kg. Taken as stated, the
/// start said liquid where the water is two-phase, the silent mass
/// `m = V*d` was read with a liquid's density and began six times too
/// heavy. Here the density is IF97's at that point for either phase,
/// and the pressure is read back from the mass: with the phase read
/// from its equation the mass starts at the two-phase 112.31 and the
/// pressure stays at its own start. `OXIDELICA_DISCRETE_START_AS_DECLARED=1`
/// takes the declared start again, so the same binary shows both.
#[test]
fn a_discrete_start_is_read_from_the_equation_that_defines_it() {
    let file = TempFile::new(
        "discrete_start_defined.mo",
        "model Phase2 function rho input Real p; input Integer phase; output Real d; \
         algorithm d := p * (if phase == 2 then 1.1231e-5 else 7.2076e-5); end rho; \
         parameter Real V = 1; Integer phase(start = 1); Real p(start = 1e7); Real m; \
         equation phase = if p > 5e6 then 2 else 1; m = V * rho(p, phase); \
         der(m) = -1e-3 * m; end Phase2;",
    );
    let run = |declared: bool| {
        let mut command = bin();
        if declared {
            command.env("OXIDELICA_DISCRETE_START_AS_DECLARED", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert!((first_row(&csv, "m") - 112.31).abs() < 1e-6);
    assert!((first_row(&csv, "p") - 1e7).abs() < 1e-3);
    let old = run(true);
    assert!(old.status.success(), "{}", stderr(&old));
    assert!((first_row(&stdout(&old), "m") - 720.76).abs() < 1e-6);
}

/// A parameter's start is not its value. `k(start = 0) = 3` computes
/// with 3, and a start read for `x` from `z = k*x` with `z(start = -6)`
/// is -2 - the root of `x*x + w = 4` the model means. Read with the
/// start written over the value, `x` was read from `-6 = 0*x`, which
/// says nothing, began at zero between the two roots, and the block
/// was refused as answered both ways. Taken with
/// `OXIDELICA_PARAM_VALUE_STATED=1` while it is measured, so the same
/// binary shows both.
#[test]
fn a_parameter_is_read_at_its_value_and_not_at_its_start() {
    let file = TempFile::new(
        "parameter_value_over_start.mo",
        "model T1 parameter Real k(start = 0) = 3; Real z(start = -6); Real x; Real w; \
         equation z = k * x; x * x + w = 4; w = 0.5 * sin(time); end T1;",
    );
    let run = |value: bool| {
        let mut command = bin();
        if value {
            command.env("OXIDELICA_PARAM_VALUE_STATED", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0"])
            .output()
            .unwrap()
    };
    let out = run(true);
    assert!(out.status.success(), "{}", stderr(&out));
    let csv = stdout(&out);
    assert!((first_row(&csv, "x") + 2.0).abs() < 1e-9, "{csv}");
    assert!((first_row(&csv, "z") + 6.0).abs() < 1e-9, "{csv}");
    let old = run(false);
    assert!(!old.status.success(), "{}", stdout(&old));
    assert!(stderr(&old).contains("on either side"), "{}", stderr(&old));
}

#[test]
fn simulate_takes_a_class_of_the_libraries_at_its_own_stop_time() {
    // Comparing two solvers runs each model to its own stop time, and a
    // wrapper `model W extends M; end W;` loses M's experiment
    // annotation: the class is named outright instead. The run also
    // says how many events changed something and where events can
    // come from, which is what the comparison reads.
    let library = TempDir::new("by-name");
    std::fs::write(
        library.0.join("Tiny.mo"),
        "package Tiny model Pulse Real x(start = 0, fixed = true); \
         discrete Real m(start = 0, fixed = true); \
         equation der(x) = 1; when sample(0.5, 1) then m = pre(m) + 1; end when; \
         annotation(experiment(StopTime = 3, Interval = 0.1)); end Pulse; end Tiny;",
    )
    .unwrap();
    let out = bin()
        .args(["simulate", "Tiny.Pulse", "--solver", "dopri45"])
        .env("OXIDELICA_LIB", library.0.to_str().unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("final point: time = 3.000000"), "{err}");
    assert!(err.contains("events: 3"), "{err}");
    assert!(err.contains("1 samples, 1 when"), "{err}");
}

/// One derivative defined twice, once by a bare name: the gear of the
/// RobotR3 writes `a_rel = der(spring.w_rel)` beside the spring's own
/// `a_rel = der(w_rel)`. The bare definition is an alias of the other
/// whichever of the two comes first. Worked out by hand: `der(w) = -w`
/// from `w = 1` gives `w = exp(-1)` at one second, and the aliases are
/// `-w`. `OXIDELICA_NO_DER_ALIAS` gives back the refusal, so the same
/// binary shows both sides.
#[test]
fn a_second_definition_of_a_derivative_by_a_bare_name_is_an_alias() {
    let alias_second = TempFile::new(
        "der_alias_second.mo",
        "model A Real w(start = 1, fixed = true); Real a; Real b; \
         equation a = der(w); b = der(w); a = -w; end A;",
    );
    let alias_first = TempFile::new(
        "der_alias_first.mo",
        "model B Real w(start = 1, fixed = true); Real b; \
         equation b = der(w); der(w) = -w; end B;",
    );
    let run = |file: &TempFile, off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_DER_ALIAS", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
            .output()
            .unwrap()
    };
    for (file, aliases) in [(&alias_second, &["a", "b"][..]), (&alias_first, &["b"][..])] {
        let out = run(file, false);
        assert!(out.status.success(), "{}", stderr(&out));
        let csv = stdout(&out);
        let w = at_time(&csv, "w", 1.0);
        assert!((w - (-1.0f64).exp()).abs() < 1e-4, "w = {w}");
        for name in aliases {
            let value = at_time(&csv, name, 1.0);
            assert!((value + w).abs() < 1e-4, "{name} = {value}, w = {w}");
        }
        let refused = run(file, true);
        assert!(!refused.status.success());
        assert!(
            stderr(&refused).contains("two equations for der(w)"),
            "{}",
            stderr(&refused)
        );
    }
}

/// A check whose message joins a value with `String(x)` has its message
/// made text when it is parsed, before the value exists, and printed
/// `x (= ? K)`. The refusal now says what the condition read when it
/// failed: here `x` is 300 plus the time and the check fails at once.
#[test]
fn a_failed_assert_names_the_values_its_condition_read() {
    let file = TempFile::new(
        "assert_values.mo",
        "model A Real x = 300 + time; parameter Real limit = 100; \
         equation assert(x < limit, \"x (= \" + String(x) + \" K)\"); end A;",
    );
    let out = bin()
        .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("assertion failed at t = 0.000000"), "{err}");
    assert!(err.contains("[\"x\" = 300, \"limit\" = 100]"), "{err}");
}

/// The connector shape the outside-stream tests share: a source pushing
/// 2 kg/s at `h = 3` from inside a wrapper whose port is joined to it.
const WRAPPED_SOURCE: &str = "connector P Real p; flow Real m_flow; stream Real h_outflow; end P; \
     model Source P port; parameter Real m = 1; parameter Real h = 1; \
     equation port.m_flow = -m; port.h_outflow = h; end Source; \
     model Wrap P port; Source s(m = 2, h = 3); equation connect(port, s.port); end Wrap; \
     model PSink P port; parameter Real h = 5; Real hin; \
     equation port.p = 0; port.h_outflow = h; hin = inStream(port.h_outflow); end PSink; \
     model FSink P port; parameter Real h = 7; Real hin; \
     equation port.m_flow = 0.5; port.h_outflow = h; hin = inStream(port.h_outflow); end FSink;";

/// An outside connector's stream member is written by the connection.
///
/// Nothing inside `Wrap` writes `port.h_outflow`: what the wrapper
/// pushes out is what its source pushes into the port, which is the
/// equation MLS 15.2 owes the outside connector. Without it the
/// outflow is an unknown nothing determines and the model is refused
/// as unbalanced. The sink hears the source's 3, which is the number
/// checked. `OXIDELICA_NO_OUTSIDE_STREAM` gives back the refusal.
#[test]
fn an_outside_port_pushes_out_what_its_inside_pushes_in() {
    let file = TempFile::new(
        "outside_stream_w1.mo",
        &format!(
            "model W1 {WRAPPED_SOURCE} Wrap w; PSink a; \
             equation connect(w.port, a.port); end W1;"
        ),
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_OUTSIDE_STREAM", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0.1", "--dt", "0.05"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(first_row(&stdout(&out), "a.hin"), 3.0);
    assert_eq!(first_row(&stdout(&out), "w.port.h_outflow"), 3.0);
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("unbalanced model"),
        "{}",
        stderr(&refused)
    );
}

/// A neighbour is weighed by the side it stands on in the shared set.
///
/// The wrapper's port is outside in its own class and inside in the
/// set of three at the top, where it pushes 2 kg/s out to the sinks.
/// Weighed as an outside connector there, its flow of -2 counted as
/// nothing coming in, and each sink heard the other sink's own outflow:
/// 4 and 5 where the source inside pushes 3. Both sinks hear 3, to
/// the floor of the weights. `OXIDELICA_NO_STREAM_SIDE_BY_SET` gives
/// back the wrong mix, which is what shows the test can tell.
#[test]
fn a_wrapper_port_is_heard_from_the_side_it_stands_on() {
    let file = TempFile::new(
        "outside_stream_w2.mo",
        &format!(
            "model W2 {WRAPPED_SOURCE} Wrap w; PSink a; FSink b; \
             equation connect(w.port, a.port); connect(w.port, b.port); end W2;"
        ),
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_STREAM_SIDE_BY_SET", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0.1", "--dt", "0.05"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    for sink in ["a.hin", "b.hin"] {
        let heard = first_row(&stdout(&out), sink);
        assert!((heard - 3.0).abs() < 1e-6, "{sink} = {heard}");
    }
    let wrong = run(true);
    assert!(wrong.status.success(), "{}", stderr(&wrong));
    assert!((first_row(&stdout(&wrong), "a.hin") - 3.0).abs() > 0.5);
}

/// A component behind a port of its class hears what stands outside.
///
/// 15.2 gives `inStream(m.h) = inStream(c.h)` for one component joined
/// to one outside port. Read as the port's own outflow, which the same
/// connection had set to the component's, each tank filled with what
/// it held. A tank taking 2 for one second from a reservoir of 5 holds
/// 10, with one box drawn round it and with two. And of two sources
/// behind one port, the one pushing 1 at 3 beside a sink of 3 at 100
/// hears the sink outside at 5 through the port carrying 2 in.
/// `OXIDELICA_NO_STREAM_THROUGH_PORT` gives back the wrong numbers.
#[test]
fn a_component_behind_a_port_hears_what_stands_outside() {
    let file = TempFile::new(
        "stream_through_port.mo",
        "model T connector P Real p; flow Real m; stream Real h; end P; \
         model Res P a; equation a.p = 0; a.h = 5; end Res; \
         model Tank P a; Real M(start = 1, fixed = true); Real U(start = 0, fixed = true); \
         equation a.m = 2; der(M) = a.m; der(U) = a.m*actualStream(a.h); a.h = U/M; end Tank; \
         model Box P o; Tank t; equation connect(t.a, o); end Box; \
         model Deep P q; Box i; equation connect(i.o, q); end Deep; \
         model S P a; parameter Real m0 = 1; parameter Real h0 = 1; Real seen; \
         equation a.m = -m0; a.h = h0; seen = inStream(a.h); end S; \
         model Pair P o; S draws(m0 = -3, h0 = 100); S gives(m0 = 1, h0 = 3); \
         equation connect(draws.a, o); connect(gives.a, o); end Pair; \
         Box b; Res rb; Deep d; Res rd; Pair j; Res rj; \
         equation connect(b.o, rb.a); connect(d.q, rd.a); connect(j.o, rj.a); end T;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_STREAM_THROUGH_PORT", "1");
        }
        let out = command
            .args(["simulate", file.path(), "--stop", "1", "--dt", "0.5"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        let text = stdout(&out);
        let mut lines = text.lines();
        let names: Vec<String> = lines.next().unwrap().split(',').map(String::from).collect();
        let last: Vec<f64> = lines
            .last()
            .unwrap()
            .split(',')
            .map(|v| v.parse().unwrap())
            .collect();
        move |name: &str| last[names.iter().position(|n| n == name).unwrap()]
    };
    let heard = run(false);
    for (name, want) in [
        ("b.t.U", 10.0),
        ("d.i.t.U", 10.0),
        // The sink hears the outside at 2 kg/s of 5 and its neighbour
        // at 1 kg/s of 3; the neighbour hears the outside alone.
        ("j.draws.seen", 13.0 / 3.0),
        ("j.gives.seen", 5.0),
    ] {
        assert!(
            (heard(name) - want).abs() < 1e-6,
            "{name} = {}",
            heard(name)
        );
    }
    let wrong = run(true);
    assert!(wrong("b.t.U").abs() < 1e-6, "{}", wrong("b.t.U"));
    assert!((wrong("j.draws.seen") - 13.0 / 3.0).abs() > 0.5);
}

/// The outflow of 15.2 over an array stream member, element by element.
///
/// A fluid port carries `Xi_outflow[nXi]`, and the flat model holds it
/// as `Xi_outflow[1]` and so on. The equation for an outside port's
/// outflow named the member whole, which no component of the flat
/// model is called, and the model was refused for it. Here the source
/// inside the wrapper pushes `{3, 0.25}` through an element of a port
/// array, and both sinks hear both elements.
/// `OXIDELICA_NO_OUTSIDE_STREAM_ELEMENTS` gives back the refusal.
#[test]
fn an_array_stream_leaves_an_outside_port_element_by_element() {
    let file = TempFile::new(
        "outside_stream_a1.mo",
        "model A1 connector P Real p; flow Real m_flow; stream Real Xi_outflow[2]; end P; \
         model Source P port; parameter Real m = 1; parameter Real X[2] = {1, 1}; \
         equation port.m_flow = -m; port.Xi_outflow = X; end Source; \
         model Wrap P ports[1]; Source s(m = 2, X = {3, 0.25}); \
         equation connect(ports[1], s.port); end Wrap; \
         model PSink P port; Real hin[2]; \
         equation port.p = 0; port.Xi_outflow = {5, 0.5}; hin = inStream(port.Xi_outflow); end PSink; \
         model FSink P port; Real hin[2]; \
         equation port.m_flow = 0.5; port.Xi_outflow = {7, 0.75}; hin = inStream(port.Xi_outflow); \
         end FSink; \
         Wrap w; PSink a; FSink b; \
         equation connect(w.ports[1], a.port); connect(w.ports[1], b.port); end A1;",
    );
    let run = |off: bool| {
        let mut command = bin();
        if off {
            command.env("OXIDELICA_NO_OUTSIDE_STREAM_ELEMENTS", "1");
        }
        command
            .args(["simulate", file.path(), "--stop", "0.1", "--dt", "0.05"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    for (column, want) in [
        ("a.hin[1]", 3.0),
        ("a.hin[2]", 0.25),
        ("b.hin[1]", 3.0),
        ("b.hin[2]", 0.25),
    ] {
        let heard = first_row(&stdout(&out), column);
        assert!((heard - want).abs() < 1e-6, "{column} = {heard}");
    }
    let refused = run(true);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("unknown variable `w.ports[1].Xi_outflow`"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn a_relation_under_smooth_is_not_an_event_source() {
    // `smooth(1, if w >= 0 then w^2 else -w^2)` says both branches meet,
    // and the specification lets a tool skip the events of the relation.
    // Taken for an indicator, it chattered at zero in IMC_DOL: 34 empty
    // events, each a new Jacobian. The value must not change either way.
    let model = TempFile::new(
        "smooth_eventless.mo",
        "model S Real w(start = -1, fixed = true); equation \
         der(w) = 1 + 0*smooth(1, if w >= 0 then w^2 else -w^2); \
         annotation(experiment(StopTime = 2)); end S;",
    );
    let on = bin().args(["simulate", model.path()]).output().unwrap();
    assert!(on.status.success(), "{}", stderr(&on));
    assert!(
        stderr(&on).contains("event sources: 0 relations"),
        "{}",
        stderr(&on)
    );
    assert!(stderr(&on).contains("w = 1.000000"), "{}", stderr(&on));
    let off = bin()
        .args(["simulate", model.path()])
        .env("OXIDELICA_NO_SMOOTH_EVENTLESS", "1")
        .output()
        .unwrap();
    assert!(
        stderr(&off).contains("event sources: 1 relations"),
        "{}",
        stderr(&off)
    );
}

#[test]
fn a_kept_smooth_gives_the_answer_and_a_bare_relation_keeps_its_event() {
    // The relation crosses zero at t = 0.73. Under `smooth` it raises no
    // event and the integral is still the analytic (1.27^3 - 0.73^3)/3.
    // The control writes the same relation bare around a real jump: it
    // must stay an event source, and the integral must come out at 1.27.
    let smooth = TempFile::new(
        "smooth_crossing.mo",
        "model S Real w(start = -0.73, fixed = true); \
         Real z(start = 0, fixed = true); equation der(w) = 1; \
         der(z) = smooth(1, if w >= 0 then w^2 else -w^2); \
         annotation(experiment(StopTime = 2)); end S;",
    );
    let out = bin()
        .args(["simulate", smooth.path(), "--solver", "bdf"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("event sources: 0 relations"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("z = 0.553123"), "{}", stderr(&out));
    let bare = TempFile::new(
        "bare_jump.mo",
        "model J Real w(start = -0.73, fixed = true); \
         Real z(start = 0, fixed = true); equation der(w) = 1; \
         der(z) = if w >= 0 then 1 else 0; \
         annotation(experiment(StopTime = 2)); end J;",
    );
    let out = bin()
        .args(["simulate", bare.path(), "--dt", "0.1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("event sources: 1 relations"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("z = 1.270000"), "{}", stderr(&out));
}

#[test]
fn why_shows_the_bounds_a_variable_declares() {
    let model = TempFile::new(
        "bounds.mo",
        "model M Real p(min = 0, max = 10, start = 1); equation der(p) = -p; end M;",
    );
    let out = bin().args(["why", model.path(), "p"]).output().unwrap();
    let text = stdout(&out);
    // A Newton step that walks a pressure below zero is a step past a
    // bound the model wrote, and the probe has to be able to see it.
    assert!(text.contains("min: 0"), "{text}");
    assert!(text.contains("max: 10"), "{text}");
}

/// `--help` prints the usage and stops, wherever it stands, rather than
/// falling through to the command it follows: `library check --help` used
/// to read the whole library.
#[test]
fn help_prints_the_usage_and_runs_nothing() {
    for args in [&["--help"][..], &["-h"], &["library", "check", "--help"]] {
        let output = bin().args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        assert!(stdout(&output).contains("Usage:"), "{args:?}");
        assert!(!stdout(&output).contains("files:"), "{args:?}");
    }
}

#[test]
fn a_reduction_of_the_index_is_counted_and_a_model_without_one_counts_none() {
    // `x = y` ties two states together and names no unknown, so the
    // matching stumbles on it and the index has to come down: the
    // reduction line counts a pass, the equations it read and the
    // definitions it gathered. A model with nothing to reduce counts
    // nothing, and the floor script's `work:` line is left as it was.
    let library = TempDir::new("reduction counts");
    std::fs::write(
        library.0.join("Lib.mo"),
        "package Lib package Examples \
         model Tied Real x(start = 1, fixed = true); Real y; Real v; Real z; \
         equation der(x) = v; der(y) = z - y; z = -v; x = y; end Tied; \
         model Plain Real x(start = 2, fixed = true); \
         equation der(x) = -(x - 1); end Plain; \
         end Examples; end Lib;",
    )
    .unwrap();
    let counts = |model: &str| -> Vec<u64> {
        let out = bin()
            .args([
                "library",
                "check",
                library.0.to_str().unwrap(),
                "--only",
                model,
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        let text = stdout(&out);
        assert!(text.contains("of which 1 flatten and 1 run"), "{text}");
        assert!(text.lines().any(|l| l.starts_with("work:")), "{text}");
        let line = text
            .lines()
            .find(|l| l.starts_with("reduction:"))
            .unwrap_or_else(|| panic!("no reduction line in: {text}"));
        line.split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .map(|n| n.parse().unwrap())
            .collect()
    };
    let symbolic = |model: &str, head: &str| -> Vec<u64> {
        let out = bin()
            .args([
                "library",
                "check",
                library.0.to_str().unwrap(),
                "--only",
                model,
            ])
            .output()
            .unwrap();
        let text = stdout(&out);
        let line = text
            .lines()
            .find(|l| l.starts_with(head))
            .unwrap_or_else(|| panic!("no {head} line in: {text}"));
        line.split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .map(|n| n.parse().unwrap())
            .collect()
    };
    // The reduction of `Tied` differentiates and folds: the simplifier
    // is called, and every call visits at least one node.
    let folded = symbolic("Lib.Examples.Tied", "symbolic:");
    assert_eq!(folded.len(), 2, "{folded:?}");
    assert!(folded[0] > 0 && folded[1] >= folded[0], "{folded:?}");
    // And it differentiates a member, so differentiation visits nodes;
    // a model with no reduction visits none of either.
    let rewritten = symbolic("Lib.Examples.Tied", "rewrites:");
    assert_eq!(rewritten.len(), 2, "{rewritten:?}");
    assert!(rewritten[1] > 0, "{rewritten:?}");
    assert_eq!(symbolic("Lib.Examples.Plain", "rewrites:")[1], 0);
    let tied = counts("Lib.Examples.Tied");
    assert_eq!(tied.len(), 3, "{tied:?}");
    assert!(tied.iter().all(|&n| n > 0), "{tied:?}");
    assert_eq!(counts("Lib.Examples.Plain"), vec![0, 0, 0]);
}

#[test]
fn a_dead_initialization_column_is_read_with_a_longer_step() {
    // `OpAmpDetailed` from the standard library, written out without it,
    // in the amplifier of `AmplifierWithOpAmpDetailed`. The initial
    // equation `r2.i = 0` reaches `opAmp.v_in` only through the gain
    // chain, whose slope at a base step of 1e-7 rounds away inside the
    // inner blocks: the column read exactly zero and the start was
    // refused as not pinning `v_in` down. The longer step reads it
    // (m782, merged in 4a2c00f0). `OXIDELICA_NO_INIT_LONG_STEP=1`
    // restores the old gate, so the same binary shows both halves.
    let file = TempFile::new("dead_init_column.mo", DEAD_INIT_COLUMN);
    let run = |old: bool| {
        let mut command = bin();
        if old {
            command.env("OXIDELICA_NO_INIT_LONG_STEP", "1");
        } else {
            command.env_remove("OXIDELICA_NO_INIT_LONG_STEP");
        }
        command
            .args(["simulate", file.path(), "--stop", "0"])
            .output()
            .unwrap()
    };
    let out = run(false);
    assert!(out.status.success(), "{}", stderr(&out));
    let old = run(true);
    assert!(!old.status.success(), "{}", stdout(&old));
    let text = stderr(&old);
    assert!(
        text.contains("initialization problem is singular"),
        "{text}"
    );
    assert!(text.contains("opAmp.v_in"), "{text}");
}

const DEAD_INIT_COLUMN: &str = r#"
model OB
  connector Pin Real v; flow Real i; end Pin;
  model R parameter Real R; Pin p; Pin n; Real i; equation p.v - n.v = R*i; p.i = i; n.i = -i; end R;
  model V parameter Real V; Pin p; Pin n; equation p.v - n.v = V; p.i + n.i = 0; end V;
  model G Pin p; equation p.v = 0; end G;
  model Op
    constant Real pi = 3.141592653589793;
    parameter Real Rdm=2.0e6; parameter Real Rcm=2.0e9; parameter Real Cin=1.4e-12;
    parameter Real Vos=1.0e-3; parameter Real I1=9e-8; parameter Real I2=7e-8;
    parameter Real Avd0_val=199526.2314968879; parameter Real Avcm_val=3.1547867224009654;
    parameter Real fp1=5.0; parameter Real fp2=2.0e6; parameter Real fp3=20.0e6; parameter Real fp4=100.0e6;
    parameter Real fz=5.0e6; parameter Real sr=0.5e6; parameter Real Rout=75.0; parameter Real Imax=25.0e-3;
    parameter Real Ts=0.0000012;
    Pin p; Pin m; Pin outp; Pin p_supply; Pin m_supply;
    Real v_pos; Real v_neg; Real v_vos; Real v_3; Real v_in; Real v_4;
    Real i_vos; Real i_3; Real i_r2; Real i_c3; Real i_4;
    Real q_fr1; Real q_fr2; Real q_fr3; Real q_sum; Real q_sum_help; Real q_fp1;
    Real v_source; Real x; Real v_out; Real i_out;
  initial equation
    v_source = q_fp1; x = 0;
  equation
    v_pos = p_supply.v; v_neg = m_supply.v;
    p.i = i_vos; m.i = i_4 - i_r2 - i_c3; 0 = i_3 + i_r2 + i_c3 - i_vos;
    p.v - m.v = v_vos + v_in; v_4 = m.v; v_3 = p.v - v_vos; v_vos = Vos;
    i_3 = I1 + v_3/Rcm; v_in = Rdm*i_r2; i_c3 = Cin*der(v_in); i_4 = I2 + v_4/Rcm;
    der(q_fr1) = 2.0*pi*fp2*(v_in - q_fr1);
    q_fr2 + (1.0/(2.0*pi*fp3))*der(q_fr2) = q_fr1 + (1.0/(2.0*pi*fz))*der(q_fr1);
    der(q_fr3) = 2.0*pi*fp4*(q_fr2 - q_fr3);
    q_sum = Avd0_val*q_fr3 + Avcm_val*(v_3 + v_4);
    q_sum_help = if q_sum > v_pos and q_fp1 >= v_pos then v_pos else if q_sum < v_neg and q_fp1 <= v_neg then v_neg else q_sum;
    der(q_fp1) = 2.0*pi*fp1*(q_sum_help - q_fp1);
    der(x) = (q_fp1 - v_source)/Ts;
    der(v_source) = smooth(0, noEvent(if der(x) > sr then sr else if der(x) < -sr then -sr else der(x)));
    v_out = outp.v; i_out = outp.i;
    i_out = if v_out > v_source + Rout*Imax then Imax else if v_out < v_source - Rout*Imax then -Imax else (v_out - v_source)/Rout;
    p_supply.i = 0; m_supply.i = 0;
  end Op;
  Op opAmp; R r(R=10000); R r1(R=20000); R r2(R=10000); V s(V=1); G g; V vp(V=15); V vm(V=-15);
initial equation
  r2.i = 0; opAmp.q_fp1 = 0; opAmp.q_fr1 = 0; opAmp.q_fr2 = 0; opAmp.q_fr3 = 0;
equation
  connect(r.n, opAmp.m); connect(r1.n, r2.p); connect(r.p, s.p); connect(r1.p, opAmp.m);
  connect(s.n, g.p); connect(opAmp.p, g.p); connect(r2.n, g.p);
  connect(opAmp.p_supply, vp.p); connect(opAmp.m_supply, vm.p); connect(vp.n, vm.n); connect(vm.n, g.p);
  connect(opAmp.outp, r2.p);
end OB;
"#;
