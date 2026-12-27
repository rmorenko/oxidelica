//! What a body does to files, carried out on a sheet over the disk.

use oxidelica_parser::ast::{BinOp, WhenAction};
use oxidelica_parser::{parse_model, Expr, Model};

/// The wrappers of `Modelica.Utilities`, as the library writes them.
const WRAPPERS: &str = "\
    function mkdir input String d; external \"C\" ModelicaInternal_mkdir(d); end mkdir; \
    function rmdir input String d; external \"C\" ModelicaInternal_rmdir(d); end rmdir; \
    function remove input String f; external \"C\" ModelicaInternal_removeFile(f); end remove; \
    function rename input String a; input String b; \
      external \"C\" ModelicaInternal_rename(a, b); end rename; \
    function copy input String a; input String b; \
      external \"C\" ModelicaInternal_copyFile(a, b); end copy; \
    function chdir input String d; external \"C\" ModelicaInternal_chdir(d); end chdir; \
    function getcwd output String d; external \"C\" d = ModelicaInternal_getcwd(0); end getcwd; \
    function full input String f; output String d; \
      external \"C\" d = ModelicaInternal_fullPathName(f); end full; \
    function stat input String d; output Integer n; \
      external \"C\" n = ModelicaInternal_stat(d); end stat; \
    function print input String s; input String f = \"\"; \
      external \"C\" ModelicaInternal_print(s, f); end print; \
    function countLines input String f; output Integer n; \
      external \"C\" n = ModelicaInternal_countLines(f); end countLines; \
    function files input String d; output Integer n; \
      external \"C\" n = ModelicaInternal_getNumberOfFiles(d); end files; \
    function names input String d; input Integer n; output String s[n]; \
      external \"C\" ModelicaInternal_readDirectory(d, n, s); end names; \
    function readLine input String f; input Integer n; output String s; output Boolean eof; \
      external \"C\" s = ModelicaInternal_readLine(f, n, eof); end readLine; \
    function readFile input String f; output String s[countLines(f)]; \
      external \"C\" ModelicaInternal_readFile(f, s, size(s, 1)); end readFile; \
    function setenv input String n; input String c; input Boolean b = false; \
      external \"C\" ModelicaInternal_setenv(n, c, b); end setenv; \
    function getenv input String n; input Boolean b = false; output String c; \
      output Boolean e; external \"C\" ModelicaInternal_getenv(n, b, c, e); end getenv; ";

/// A directory of the disk for one test, empty, and its path as a
/// model writes it.
fn scratch(name: &str) -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("oxidelica_files_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.display().to_string().replace('\\', "/");
    (dir, path)
}

/// A model whose event runs `body` over the locals declared, `d` being
/// the directory and `n` the number answered with.
fn model(dir: &str, locals: &str, body: &str) -> Result<Model, String> {
    parse_model(&format!(
        "model M {WRAPPERS} \
         function f input String d; input Real u; output Integer n; \
           protected {locals} algorithm {body} end f; \
         Real y; algorithm when initial() then y := f(\"{dir}\", time); end when; end M;"
    ))
    .map_err(|why| why.to_string())
}

/// The number the event came to.
fn answer(model: &Model) -> f64 {
    let said = model
        .when_clauses
        .iter()
        .flat_map(|clause| &clause.branches)
        .flat_map(|branch| &branch.actions)
        .find_map(|action| match action {
            WhenAction::Assign(name, value) if name == "y" => Some(value.clone()),
            _ => None,
        });
    number(&said.expect("the event gives `y` a value"))
}

/// Arithmetic over digits, worked out. Anything else left standing is
/// a call or a name, and no answer.
fn number(expr: &Expr) -> f64 {
    match expr {
        Expr::Number(number) => *number,
        Expr::Bin(BinOp::Add, a, b) => number(a) + number(b),
        Expr::Bin(BinOp::Mul, a, b) => number(a) * number(b),
        Expr::If(condition, a, b) => match **condition {
            Expr::Bool(true) => number(a),
            Expr::Bool(false) => number(b),
            ref other => panic!("a choice on {other:?}"),
        },
        other => panic!("`y` holds {other:?}"),
    }
}

fn fails(model: &Model) -> bool {
    model
        .asserts
        .iter()
        .any(|(check, _)| *check == Expr::Bool(false))
}

#[test]
fn a_directory_is_made_moved_and_removed_without_touching_the_disk() {
    let (dir, path) = scratch("directories");
    let m = model(
        &path,
        "Integer a; Integer b; Integer c; Integer e; String here; String there;",
        "a := stat(d + \"/one\"); mkdir(d + \"/one\"); b := stat(d + \"/one\"); \
         chdir(d + \"/one\"); there := getcwd(); chdir(\"..\"); here := getcwd(); \
         assert(there == here + \"/one\", \"the place\"); \
         assert(full(\"one\") == there, \"the full name\"); \
         rename(d + \"/one\", d + \"/two\"); \
         c := stat(d + \"/one\"); e := stat(\"two\"); rmdir(\"two\"); \
         n := 10000*a + 1000*b + 100*c + 10*e + stat(d + \"/two\");",
    )
    .expect("a body whose files are followed");
    // No file is 1 and a directory 3, as `Types.FileType` counts them.
    assert_eq!(answer(&m), 13131.0);
    assert!(!fails(&m), "{:?}", m.asserts);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_is_read_back_as_the_body_left_it() {
    let (dir, path) = scratch("lines");
    std::fs::write(dir.join("old.txt"), "zero\n").unwrap();
    let m = model(
        &path,
        "String l[2]; String s; Boolean eof; Integer a; Integer b; Integer c;",
        "print(\"to the terminal\"); \
         a := countLines(d + \"/old.txt\"); \
         print(\"one\", d + \"/old.txt\"); \
         l := readFile(d + \"/old.txt\"); b := countLines(d + \"/old.txt\"); \
         assert(l[1] == \"zero\" and l[2] == \"one\", \"the lines\"); \
         (s, eof) := readLine(d + \"/old.txt\", 3); \
         assert(s == \"\" and eof, \"past the end\"); \
         copy(d + \"/old.txt\", d + \"/new.txt\"); \
         l := names(d, files(d)); \
         assert(l[1] == \"new.txt\" and l[2] == \"old.txt\", \"the names\"); \
         remove(d + \"/old.txt\"); c := files(d); \
         n := 1000*a + 100*b + 10*c + stat(d + \"/old.txt\");",
    )
    .expect("a file whose text is followed");
    assert_eq!(answer(&m), 1211.0);
    assert!(!fails(&m), "{:?}", m.asserts);
    // The disk has what it had.
    assert_eq!(
        std::fs::read_to_string(dir.join("old.txt")).unwrap(),
        "zero\n"
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A check that does not hold is seen not to: the bodies above would
/// pass as well with their checks read by nobody.
#[test]
fn a_wrong_line_fails_the_check_that_reads_it() {
    let (dir, path) = scratch("wrong");
    let wrong = model(
        &path,
        "String s; Boolean eof;",
        "print(\"one\", d + \"/a\"); (s, eof) := readLine(d + \"/a\", 1); \
         assert(s == \"two\", \"the line\"); n := 1;",
    )
    .unwrap();
    assert!(fails(&wrong), "{:?}", wrong.asserts);
    // And so does what the C stops at.
    for body in [
        "mkdir(d); n := 1;",
        "rmdir(d + \"/none\"); n := 1;",
        "rmdir(d + \"/none\"); n := stat(d);",
        "rename(d + \"/none\", d + \"/b\"); n := 1;",
        "copy(d, d + \"/b\"); n := 1;",
        "chdir(d + \"/none\"); n := 1;",
        "print(\"x\", d + \"/none/a\"); n := 1;",
        "mkdir(d + \"/a\"); print(\"x\", d + \"/a/b\"); rmdir(d + \"/a\"); n := 1;",
    ] {
        let m = model(&path, "", body).unwrap();
        assert!(fails(&m), "`{body}` passed: {:?}", m.asserts);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every call acts once, wherever the value of it is asked for, and a
/// local read from a file keeps what it read.
#[test]
fn a_call_that_writes_and_answers_writes_once() {
    let (dir, path) = scratch("once");
    let run = |body: &str| {
        parse_model(&format!(
            "model M {WRAPPERS} \
             function add input String f; output Integer n; \
               algorithm print(\"x\", f); n := countLines(f); end add; \
             function f input String d; output Integer n; \
               protected String p = d + \"/a\"; Integer first = add(p); \
                 Integer kept = countLines(p); Integer a; Integer b; \
               algorithm {body} n := 1000*first + 100*kept + 10*a + b; end f; \
             Real y; algorithm when initial() then y := f(\"{path}\"); end when; end M;"
        ))
        .map_err(|why| why.to_string())
    };
    assert_eq!(
        answer(&run("a := 1 + add(p); b := add(p);").unwrap()),
        1133.0
    );
    // A condition that writes is not followed, and says so.
    let refused = run("a := 1; if add(p) == 2 then b := add(p); else b := 0; end if;")
        .expect_err("a condition that writes");
    assert!(
        refused.contains("changes a file as it is asked"),
        "{refused}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_variable_the_body_set_is_read_back_and_no_other() {
    let (dir, path) = scratch("variables");
    let m = model(
        &path,
        "String c; Boolean e;",
        "setenv(\"#oxidelica\", \"/a/b\", b = true); \
         (c, e) := getenv(\"#oxidelica\", b = true); \
         assert(e and c == \"/a/b\", \"the variable\"); n := if e then 1 else 0;",
    )
    .expect("a variable the body set");
    assert_eq!(answer(&m), 1.0);
    assert!(!fails(&m), "{:?}", m.asserts);
    assert!(std::env::var_os("#oxidelica").is_none());
    let foreign = model(
        &path,
        "String c; Boolean e;",
        "setenv(\"#oxidelica\", \"x\"); (c, e) := getenv(\"PATH\"); n := 1;",
    )
    .expect_err("the desk's own variables are not the model's");
    assert!(foreign.contains("ModelicaInternal_getenv"), "{foreign}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where the sheet cannot follow, a read after it is refused by name
/// rather than answered from the disk.
#[test]
fn what_is_not_followed_is_not_read() {
    let (dir, path) = scratch("lost");
    std::fs::create_dir(dir.join("theirs")).unwrap();
    for (body, why) in [
        (
            "if u > 1 then mkdir(d + \"/a\"); end if; n := stat(d + \"/a\");",
            "a condition only the run knows",
        ),
        (
            "mkdir(d + String(u)); n := stat(d + \"/a\");",
            "which is not settled",
        ),
        (
            "print(String(u), d + \"/a\"); n := countLines(d + \"/a\");",
            "no file whose text is known",
        ),
        (
            "rename(d + \"/theirs\", d + \"/ours\"); n := stat(d + \"/ours\");",
            "is not followed here",
        ),
        (
            "mkdir(d + \"/a\"); chdir(d + \"/a\"); rmdir(d + \"/a\"); n := stat(d);",
            "was removed",
        ),
        (
            "mkdir(d + \"/a\"); n := stat(d + String(u));",
            "is not settled",
        ),
        (
            "mkdir(d + \"/a\"); n := files(d + \"/b\");",
            "is no directory",
        ),
    ] {
        let said = model(&path, "", body).expect_err(body);
        assert!(said.contains(why), "`{body}` said: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two branches that only read, or a change the condition settles, lose
/// nothing.
#[test]
fn a_settled_condition_is_followed() {
    let (dir, path) = scratch("branches");
    let m = model(
        &path,
        "Integer a;",
        "a := stat(d); if a == 3 then mkdir(d + \"/a\"); else rmdir(d); end if; \
         for i in 1:3 loop print(\"x\", d + \"/a/lines\"); end for; \
         n := 10*stat(d + \"/a\") + countLines(d + \"/a/lines\");",
    )
    .expect("a branch the compiler takes");
    assert_eq!(answer(&m), 33.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A column added up beside the writing is the same column whatever was
/// written, and asking it anew after every line runs out of depth.
#[test]
fn a_long_sum_beside_a_print_keeps_its_depth() {
    let (dir, path) = scratch("depth");
    let m = model(
        &path,
        "Real at;",
        "at := 0.5; for i in 1:60 loop at := at + 0.25; print(String(at), d + \"/a\"); end for; \
         n := countLines(d + \"/a\");",
    )
    .expect("a sum of sixty steps");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(answer(&m), 60.0);
}

/// `Files.remove` asks what a path is before it takes it away, and the
/// asking comes before anything was changed: a branch on it is one the
/// compiler takes, and what is written after is still followed.
#[test]
fn a_file_asked_about_first_and_then_written_is_followed() {
    let (dir, path) = scratch("first");
    std::fs::write(dir.join("a"), "one\ntwo\n").unwrap();
    let m = model(
        &path,
        "",
        "if stat(d + \"/a\") == 2 then remove(d + \"/a\"); end if; \
         print(\"new\", d + \"/a\"); n := countLines(d + \"/a\");",
    )
    .expect("a branch the disk settles");
    assert_eq!(answer(&m), 1.0);
    let kept = std::fs::read_to_string(dir.join("a")).unwrap();
    assert_eq!(kept, "one\ntwo\n", "the disk is not touched");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A call standing as a statement names an enumeration's literal by a
/// path of the scope it is written in, as a call with a value may.
#[test]
fn a_literal_handed_to_a_statement_call_is_placed_where_it_is_written() {
    let holds = |literal: &str| {
        let m = parse_model(&format!(
            "model A \
             function check type H = enumeration(a, b); input H h = H.a; \
               algorithm assert(h == H.b, \"is a\"); end check; \
             function f import S = A.check; output Real y; \
               algorithm S(h = S.H.{literal}); y := 1; end f; \
             Real y = f(); end A;"
        ))
        .expect("a literal reached through an import");
        match &m.asserts[0].0 {
            Expr::Rel(_, handed, wanted) => number(handed) == number(wanted),
            other => panic!("the check came to {other:?}"),
        }
    };
    assert!(holds("b"));
    assert!(!holds("a"));
}
