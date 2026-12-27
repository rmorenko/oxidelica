//! The file system and the environment a body changes, held here and
//! never on the desk.
//!
//! A function of `Modelica.Utilities` may make a directory, write a
//! file, move to another place and then ask what is there. The C does
//! all of that for real. A compiler that did would leave directories
//! beside itself for having read a model, and answer differently the
//! second time. So what a body does is written on a sheet laid over the
//! disk: what the sheet speaks for is answered from it, what it says
//! nothing about is read from the disk, and nothing is ever written
//! there. Environment variables have no disk under them: only what the
//! body itself set is answered, since any other is a fact about the
//! desk and not about the model.
//!
//! The sheet lasts as long as the outermost body being walked and
//! starts empty with it. A read made while it is empty is left standing
//! as before, but for the names a directory holds: a call left standing
//! is answered at the end of flattening from the disk, which is what the
//! disk was before the body touched anything. Once the body has touched
//! something, a read is answered on the spot, because later is too late -
//! the next statement may move the file.
//!
//! Every change gives the sheet a number of its own, and the tables of
//! remembered answers carry that number: `stat(d)` before `mkdir(d)`
//! and after it are one question asked of two worlds.
//!
//! What the sheet cannot follow - a path nothing settles, a change under
//! a condition only the run knows - loses it, and a read after that is
//! refused by name. Names are compared as they are written, so on a disk
//! that folds case two spellings of one file are two files here.

use super::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// What the sheet says stands at a path.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// Nothing, whatever the disk says.
    Gone,
    /// A directory made here, holding only what the sheet puts in it.
    Directory,
    /// A file, and its text where that is known.
    File(Option<String>),
}

/// What a path names, disk and sheet together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Nothing,
    File,
    Directory,
    Special,
}

/// The sheet itself.
#[derive(Clone, Debug, Default)]
pub(super) struct Sheet {
    /// Zero while nothing has been changed.
    number: usize,
    known: BTreeMap<String, Node>,
    place: Option<String>,
    variables: BTreeMap<String, Option<String>>,
    lost: Option<String>,
}

thread_local! {
    static SHEET: RefCell<Sheet> = RefCell::new(Sheet::default());
    /// The number of the sheet in hand, read on every asking.
    static NUMBER: Cell<usize> = const { Cell::new(0) };
    /// The last number given out. No two states share one, not even
    /// two states of two bodies.
    static GIVEN: Cell<usize> = const { Cell::new(0) };
    static TEXTS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static BODIES: Cell<usize> = const { Cell::new(0) };
}

/// The strings the class being instantiated settled, for the paths its
/// algorithm sections hand on. Kept apart from the table every body
/// folds with: a path named by a parameter has to be read here, and
/// nothing else is decided by it that was not before.
pub(super) struct Texts(HashMap<String, String>);

impl Texts {
    pub(super) fn in_view(texts: &HashMap<String, String>) -> Self {
        Texts(TEXTS.with(|held| held.replace(texts.clone())))
    }
}

impl Drop for Texts {
    fn drop(&mut self) {
        TEXTS.with(|held| *held.borrow_mut() = std::mem::take(&mut self.0));
    }
}

fn texts() -> HashMap<String, String> {
    let mut all = TEXTS.with(|held| held.borrow().clone());
    all.extend(statements::texts_in_view());
    all
}

/// Whether files are left to the disk and effects to nobody, as they
/// were before, so that one binary gives both numbers.
pub(super) fn off() -> bool {
    std::env::var_os("OXIDELICA_NO_SYMBOLIC_FILES").is_some()
}

/// A body being walked. The outermost one brings a clean sheet and
/// takes it away.
pub(super) struct Body;

impl Body {
    pub(super) fn open() -> Self {
        BODIES.with(|open| open.set(open.get() + 1));
        Body
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        let left = BODIES.with(|open| {
            open.set(open.get() - 1);
            open.get()
        });
        if left == 0 && number() != 0 {
            put_back(Sheet::default());
        }
    }
}

/// Which state of the sheet is in hand: zero before anything changed.
pub(super) fn number() -> usize {
    NUMBER.with(Cell::get)
}

/// The sheet as it stands, to be put back if what follows is a try.
pub(super) fn mark() -> Sheet {
    match number() {
        0 => Sheet::default(),
        _ => SHEET.with(|held| held.borrow().clone()),
    }
}

/// Undo everything since `mark`.
pub(super) fn put_back(mark: Sheet) {
    NUMBER.with(|held| held.set(mark.number));
    SHEET.with(|held| *held.borrow_mut() = mark);
}

/// Undo what was done since `mark`, and own up to not knowing what is
/// there now - where anything was done at all.
pub(super) fn lose_since(mark: Sheet, why: &str) {
    if number() != mark.number {
        put_back(mark);
        lose(why);
    }
}

/// Own up to not knowing what the files are any more.
pub(super) fn lose(why: &str) {
    changed(|sheet| sheet.lost = Some(why.to_string()));
}

fn changed<T>(by: impl FnOnce(&mut Sheet) -> T) -> T {
    let next = GIVEN.with(|given| {
        given.set(given.get() + 1);
        given.get()
    });
    NUMBER.with(|held| held.set(next));
    SHEET.with(|held| {
        let mut sheet = held.borrow_mut();
        sheet.number = next;
        by(&mut sheet)
    })
}

/// The outside names that ask rather than do.
const READS: [&str; 9] = [
    "ModelicaInternal_stat",
    "ModelicaInternal_countLines",
    "ModelicaInternal_getNumberOfFiles",
    "ModelicaInternal_readDirectory",
    "ModelicaInternal_readLine",
    "ModelicaInternal_readFile",
    "ModelicaInternal_getcwd",
    "ModelicaInternal_getenv",
    "ModelicaInternal_fullPathName",
];

/// Whether an expression holds a read left standing, whose answer is
/// what the disk said when it was made.
pub(super) fn holds_a_read(expr: &Expr) -> bool {
    let mut found = false;
    expr.for_each(&mut |inner| {
        found |= matches!(inner, Expr::Call(name, _) if READS.contains(&name.as_str()));
    });
    found && !off()
}

/// Whether an expression calls a function that is one of those reads.
/// Such a value belongs to the moment it is written in, not to the
/// moment something first looks at it.
pub(super) fn calls_a_read(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> bool {
    let mut found = false;
    expr.for_each(&mut |inner| {
        if let Expr::Call(name, _) = inner {
            found = found
                || lookup(registry, name, scope, imports)
                    .and_then(|class| class.external_call.as_ref())
                    .is_some_and(|call| READS.contains(&call.called.as_str()));
        }
    });
    found && !off()
}

/// Separators the way the library's C hands them back.
pub(super) fn unix_slashes(path: &str) -> String {
    match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path.to_string(),
    }
}

/// The directory the compiler was started in, as `getcwd` says it.
pub(super) fn started_in() -> Option<String> {
    let place = std::env::current_dir().ok()?;
    Some(unix_slashes(&place.to_string_lossy()))
}

fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((above, _)) => above,
    }
}

impl Sheet {
    pub(super) fn number(&self) -> usize {
        self.number
    }

    fn place(&self) -> String {
        match &self.place {
            Some(place) => place.clone(),
            None => started_in().unwrap_or_else(|| ".".to_string()),
        }
    }

    /// The one spelling a path is known by here: from the root, with
    /// `.` and `..` walked out and the disk's own links followed.
    fn named(&self, path: &str) -> String {
        let path = unix_slashes(path);
        let whole = match path.starts_with('/') || std::path::Path::new(&path).is_absolute() {
            true => path,
            false => format!("{}/{path}", self.place()),
        };
        let mut so_far = String::new();
        for (at, step) in whole.split('/').enumerate() {
            match step {
                "" | "." => {}
                ".." => so_far.truncate(so_far.rfind('/').unwrap_or(0)),
                step => {
                    // `C:` of a drive has no slash before it.
                    if at > 0 {
                        so_far.push('/');
                    }
                    so_far.push_str(step);
                    if self.known.contains_key(&so_far) || self.covered(&so_far) {
                        continue;
                    }
                    let a_link = std::fs::symlink_metadata(&so_far)
                        .is_ok_and(|held| held.file_type().is_symlink());
                    if let (true, Ok(real)) = (a_link, std::fs::canonicalize(&so_far)) {
                        so_far = unix_slashes(&real.to_string_lossy());
                    }
                }
            }
        }
        match so_far.is_empty() {
            true => "/".to_string(),
            false => so_far,
        }
    }

    /// Whether the sheet speaks for what is under a path's nearest
    /// known directory, so that the disk is not to be asked.
    fn covered(&self, path: &str) -> bool {
        path.char_indices()
            .filter(|(at, letter)| *letter == '/' && *at > 0)
            .any(|(at, _)| self.known.contains_key(&path[..at]))
    }

    fn kind(&self, path: &str) -> Kind {
        match self.known.get(path) {
            Some(Node::Gone) => Kind::Nothing,
            Some(Node::Directory) => Kind::Directory,
            Some(Node::File(_)) => Kind::File,
            None if self.covered(path) => Kind::Nothing,
            None => match std::fs::metadata(path) {
                Err(_) => Kind::Nothing,
                Ok(held) if held.is_file() => Kind::File,
                Ok(held) if held.is_dir() => Kind::Directory,
                Ok(_) => Kind::Special,
            },
        }
    }

    /// The text of a file, where it is a file and its text is known.
    fn text(&self, path: &str) -> Option<String> {
        match self.known.get(path) {
            Some(Node::File(text)) => text.clone(),
            Some(_) => None,
            None if self.covered(path) => None,
            None => std::fs::read_to_string(path).ok(),
        }
    }

    /// The names a directory holds, sorted: the C gives them in any
    /// order, and an order of the disk's choosing would be a different
    /// answer on every desk.
    fn held_in(&self, path: &str) -> std::collections::BTreeSet<String> {
        let under = format!("{}/", path.trim_end_matches('/'));
        let mut names: std::collections::BTreeSet<String> = Default::default();
        if !self.known.contains_key(path) && !self.covered(path) {
            if let Ok(listed) = std::fs::read_dir(path) {
                names.extend(
                    listed
                        .flatten()
                        .map(|entry| entry.file_name().to_string_lossy().into_owned()),
                );
            }
        }
        for (known, node) in &self.known {
            if let Some(name) = known.strip_prefix(&under).filter(|n| !n.contains('/')) {
                match node {
                    Node::Gone => names.remove(name),
                    _ => names.insert(name.to_string()),
                };
            }
        }
        names
    }

    /// Take a path off, with everything the sheet put under it.
    fn drop_under(&mut self, path: &str) {
        let under = format!("{path}/");
        self.known.retain(|known, _| !known.starts_with(&under));
        self.known.insert(path.to_string(), Node::Gone);
    }

    /// Whether the working directory is this one or below it.
    fn stands_in(&self, path: &str) -> bool {
        let place = self.named(&self.place());
        place == path || place.starts_with(&format!("{path}/"))
    }

    fn print(&mut self, path: &str, line: Option<String>) -> Result<(), String> {
        let at = self.named(path);
        let before = match self.kind(&at) {
            Kind::File => self.text(&at),
            Kind::Nothing if self.kind(parent(&at)) == Kind::Directory => Some(String::new()),
            _ => return Err(format!("Not possible to open file \"{path}\" for writing")),
        };
        let after = before.zip(line).map(|(before, line)| before + &line + "\n");
        self.known.insert(at, Node::File(after));
        Ok(())
    }

    fn make_directory(&mut self, path: &str) -> Result<(), String> {
        let at = self.named(path);
        if self.kind(&at) != Kind::Nothing || self.kind(parent(&at)) != Kind::Directory {
            return Err(format!("Not possible to create new directory \"{path}\""));
        }
        self.known.insert(at, Node::Directory);
        Ok(())
    }

    fn remove(&mut self, path: &str, directories_only: bool) -> Result<(), String> {
        let at = self.named(path);
        let may = match self.kind(&at) {
            Kind::Directory => self.held_in(&at).is_empty(),
            Kind::File => !directories_only,
            _ => false,
        };
        if !may {
            return Err(format!("Not possible to remove \"{path}\""));
        }
        if self.stands_in(&at) {
            self.lost = Some(format!("`{path}`, the directory it stands in, was removed"));
        }
        self.drop_under(&at);
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (old, new) = (self.named(from), self.named(to));
        let failed = || Err(format!("renaming \"{from}\" to \"{to}\" failed"));
        let what = self.kind(&old);
        let free = match (what, self.kind(&new)) {
            (Kind::Nothing, _) => false,
            (_, Kind::Nothing) => self.kind(parent(&new)) == Kind::Directory,
            (Kind::File, Kind::File) => true,
            (Kind::Directory, Kind::Directory) => old == new || self.held_in(&new).is_empty(),
            _ => false,
        };
        if !free || new.starts_with(&format!("{old}/")) {
            return failed();
        }
        if old == new {
            return Ok(());
        }
        // A directory of the disk's own would have to be carried over
        // whole, and one the body stands in changes the name of where
        // it stands. Neither is followed.
        let ours = matches!(self.known.get(&old), Some(Node::Directory));
        if (what != Kind::File && !ours) || self.stands_in(&old) {
            self.lost = Some(format!("`{from}` was renamed, which is not followed here"));
            return Ok(());
        }
        let mut moved = vec![(
            new.clone(),
            match what {
                Kind::File => Node::File(self.text(&old)),
                _ => Node::Directory,
            },
        )];
        let under = format!("{old}/");
        for (known, node) in &self.known {
            if let Some(rest) = known.strip_prefix(&under) {
                moved.push((format!("{new}/{rest}"), node.clone()));
            }
        }
        self.drop_under(&old);
        self.drop_under(&new);
        self.known.extend(moved);
        Ok(())
    }

    fn copy(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (old, new) = (self.named(from), self.named(to));
        if self.kind(&old) != Kind::File
            || self.kind(&new) != Kind::Nothing
            || self.kind(parent(&new)) != Kind::Directory
        {
            return Err(format!("\"{from}\" cannot be copied to \"{to}\""));
        }
        let text = self.text(&old);
        self.known.insert(new, Node::File(text));
        Ok(())
    }

    fn move_to(&mut self, path: &str) -> Result<(), String> {
        let at = self.named(path);
        if self.kind(&at) != Kind::Directory {
            return Err(format!(
                "Not possible to change current working directory to \"{path}\""
            ));
        }
        self.place = Some(at);
        Ok(())
    }
}

/// Carry out what a body written outside Modelica is called for, on the
/// sheet.
///
/// The answer is the check the C makes: where it would stop the run -
/// a directory that is there already, a file that is not - the check
/// given back is a false one with what the C says, so that an `if`
/// guards it like any other. A name that changes nothing kept here is
/// answered with no check at all.
pub(super) fn carried_out(
    class: &ClassDef,
    args: &[Expr],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
) -> Result<Vec<(Expr, String)>, String> {
    let Some(call) = &class.external_call else {
        return Ok(Vec::new());
    };
    let wanted = match call.called.as_str() {
        "ModelicaInternal_print" | "ModelicaInternal_rename" | "ModelicaInternal_copyFile" => 2,
        "ModelicaInternal_mkdir"
        | "ModelicaInternal_rmdir"
        | "ModelicaInternal_removeFile"
        | "ModelicaInternal_chdir" => 1,
        "ModelicaInternal_setenv" => 2,
        _ => return Ok(Vec::new()),
    };
    if off() || BODIES.with(Cell::get) == 0 {
        return Ok(Vec::new());
    }
    let bound = inlining::external_arguments_bound(class, args, call, registry)?;
    let args = bound.as_deref().unwrap_or(args);
    let texts = texts();
    let said = |at: usize| {
        args.get(at)
            .and_then(|arg| strings::text_of(arg, &texts, consts))
    };
    let (first, second) = (said(0), said(1));
    let done = match (call.called.as_str(), first, second) {
        // An empty name is the terminal, and there is none here.
        ("ModelicaInternal_print", _, Some(path)) if path.is_empty() => return Ok(Vec::new()),
        ("ModelicaInternal_print", line, Some(path)) => changed(|sheet| sheet.print(&path, line)),
        ("ModelicaInternal_setenv", Some(name), content) => changed(|sheet| {
            sheet.variables.insert(name, content);
            Ok(())
        }),
        ("ModelicaInternal_mkdir", Some(path), _) => changed(|sheet| sheet.make_directory(&path)),
        ("ModelicaInternal_rmdir", Some(path), _) => changed(|sheet| sheet.remove(&path, true)),
        ("ModelicaInternal_removeFile", Some(path), _) => {
            changed(|sheet| sheet.remove(&path, false))
        }
        ("ModelicaInternal_chdir", Some(path), _) => changed(|sheet| sheet.move_to(&path)),
        ("ModelicaInternal_rename", Some(from), Some(to)) => {
            changed(|sheet| sheet.rename(&from, &to))
        }
        ("ModelicaInternal_copyFile", Some(from), Some(to)) => {
            changed(|sheet| sheet.copy(&from, &to))
        }
        _ => {
            let unread = args
                .iter()
                .take(wanted)
                .find(|arg| strings::text_of(arg, &texts, consts).is_none())
                .map(names::sketch)
                .unwrap_or_default();
            changed(|sheet| {
                sheet.lost = Some(format!(
                    "`{}` was called with `{unread}`, which is not settled",
                    class.name
                ))
            });
            Ok(())
        }
    };
    Ok(match done {
        Ok(()) => Vec::new(),
        Err(why) => vec![(Expr::Bool(false), why)],
    })
}

/// What a read comes to once the body has changed something, given to
/// the outputs the wrapper declares.
///
/// `None` where nothing was changed or the name is not a read: the call
/// goes the way it always went.
pub(super) fn read_back(
    class: &ClassDef,
    args: &[Expr],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
) -> Result<Option<Vec<(String, Expr)>>, String> {
    let Some(call) = &class.external_call else {
        return Ok(None);
    };
    let called = call.called.as_str();
    // The names of a directory are answered here whatever was changed:
    // nothing further on would answer a call for them left standing.
    let listing = called == "ModelicaInternal_readDirectory" && !off();
    if (number() == 0 && !listing) || !READS.contains(&called) {
        return Ok(None);
    }
    let complaint = |why: String| {
        format!(
            "`{}` reads the files as the body before it left them, and {why}",
            class.name
        )
    };
    let refused = |why: String| Err(complaint(why));
    let sheet = mark();
    if let Some(why) = &sheet.lost {
        return refused(format!("that is no longer known here: {why}"));
    }
    let texts = texts();
    let said = |at: usize| -> Result<String, String> {
        let settled = args.get(at).and_then(|arg| match arg {
            Expr::NamedArg(_, value) => strings::text_of(value, &texts, consts),
            arg => strings::text_of(arg, &texts, consts),
        });
        settled.ok_or_else(|| {
            complaint(format!(
                "`{}` is not settled",
                args.get(at).map(names::sketch).unwrap_or_default()
            ))
        })
    };
    let text_of_file = |path: &str| -> Result<String, String> {
        sheet
            .text(&sheet.named(path))
            .ok_or_else(|| complaint(format!("`{path}` is no file whose text is known")))
    };
    let whole = |number: usize| Expr::Number(number as f64);
    let answers = match called {
        "ModelicaInternal_getcwd" => vec![Expr::Str(sheet.place())],
        "ModelicaInternal_fullPathName" => {
            let path = said(0)?;
            if sheet.place.is_none() || path.starts_with("modelica://") {
                return Ok(None);
            }
            vec![Expr::Str(sheet.named(&path))]
        }
        "ModelicaInternal_stat" => {
            vec![whole(match sheet.kind(&sheet.named(&said(0)?)) {
                Kind::Nothing => 1,
                Kind::File => 2,
                Kind::Directory => 3,
                Kind::Special => 4,
            })]
        }
        "ModelicaInternal_getNumberOfFiles" => {
            let path = said(0)?;
            let at = sheet.named(&path);
            if sheet.kind(&at) != Kind::Directory {
                return refused(format!("`{path}` is no directory"));
            }
            vec![whole(sheet.held_in(&at).len())]
        }
        "ModelicaInternal_readDirectory" => {
            let path = said(0)?;
            let at = sheet.named(&path);
            if sheet.kind(&at) != Kind::Directory {
                return refused(format!("`{path}` is no directory"));
            }
            vec![Expr::Array(
                sheet.held_in(&at).into_iter().map(Expr::Str).collect(),
            )]
        }
        "ModelicaInternal_countLines" => vec![whole(text_of_file(&said(0)?)?.lines().count())],
        "ModelicaInternal_readFile" => vec![Expr::Array(
            text_of_file(&said(0)?)?
                .lines()
                .map(|line| Expr::Str(line.to_string()))
                .collect(),
        )],
        "ModelicaInternal_readLine" => {
            let text = text_of_file(&said(0)?)?;
            let Some(at) = args
                .get(1)
                .and_then(|arg| statements::settled_truth(arg, consts, &texts))
                .filter(|at| *at >= 1.0 && at.fract() == 0.0)
            else {
                return refused("the line asked for is not a settled whole number".to_string());
            };
            let line = text.lines().nth(at as usize - 1);
            vec![
                Expr::Str(line.unwrap_or("").to_string()),
                Expr::Bool(line.is_none()),
            ]
        }
        // `ModelicaInternal_getenv`. A variable the body did not set is
        // the desk's, and stays refused as it always was.
        _ => {
            let name = said(0)?;
            match sheet.variables.get(&name) {
                None => return Ok(None),
                Some(None) => return refused(format!("what `{name}` was set to is not settled")),
                Some(Some(content)) => vec![Expr::Str(content.clone()), Expr::Bool(true)],
            }
        }
    };
    let outputs = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Output)
        .map(|output| output.name.clone());
    Ok(Some(outputs.zip(answers).collect()))
}
