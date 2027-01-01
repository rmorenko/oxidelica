//! Constants of a model, read by the classes written inside it.
//!
//! A class may name a constant of any class it is written inside
//! (5.3.1), a model as well as a package. A package has one value for
//! each of its constants; a model has one for each of its instances,
//! `N n(c = 3)`, and what is written inside is read once for all of
//! them. So the value is taken from the instance being built, and every
//! table of answers that a constant may have gone into is asked with
//! the instance beside the question ([`world`]).
//!
//! What is read with no instance standing, a body left for the run to
//! walk or `n.f(x)` written outside `n`, says one number only where
//! every instance of the model agrees on it, and is refused otherwise.

use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// What an instance was given for the constants of its class.
struct Built {
    class: String,
    /// The instance path, as `Flat::instances` spells it.
    origin: String,
    given: Vec<(String, Expr)>,
    /// The path of the instance, empty at the top.
    path: String,
    /// The packages its constants are written on that it was given
    /// others for, and what they stand for now.
    packages: Vec<(String, String)>,
    /// Those given with values of their own, which are not read.
    unread: Vec<String>,
    /// Whether every constant is worth what its declaration says.
    plain: bool,
}

type Stack = Vec<Rc<Built>>;

thread_local! {
    /// The instances being built that have, or inherit, a class that may
    /// read their constants, the innermost last.
    static BUILT: RefCell<Stack> = const { RefCell::new(Vec::new()) };
    /// Every different stack of instances built so far, the instance it
    /// was built for last.
    static SEEN: RefCell<(HashSet<String>, Vec<Stack>)> = RefCell::new(Default::default());
    /// Whether any of them gives a constant another value than its
    /// declaration does.
    static UNLIKE: Cell<bool> = const { Cell::new(false) };
    /// What a constant was read as with no instance of its model being
    /// built.
    static LOOSE: RefCell<HashMap<(String, String), Expr>> = RefCell::new(HashMap::new());
    /// The first constant asked for with no instance standing that the
    /// instances do not agree on, as the refusal it is owed.
    static DIFFERS: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Whether a class changes nothing in the constants it inherits from
    /// a model that holds classes.
    static UNCHANGED: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    /// What a constant of a model was read as, by model and by name.
    static READ: RefCell<HashMap<(String, String), Option<Expr>>> = RefCell::new(HashMap::new());
    /// The models that hold both a constant and a class.
    static HOLDERS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
}

/// Whether the constants of a model are kept from the classes written
/// inside it: `OXIDELICA_MODEL_CONSTANTS_UNSEEN=1`, the old reading.
pub(crate) fn unseen() -> bool {
    static UNSEEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNSEEN.get_or_init(|| std::env::var_os("OXIDELICA_MODEL_CONSTANTS_UNSEEN").is_some())
}

/// Whether a constant of a model is held to one value over all of its
/// instances, and two that differ are refused:
/// `OXIDELICA_INSTANCE_CONSTANTS_ONE=1`, the old reading.
fn one_for_all() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(|| std::env::var_os("OXIDELICA_INSTANCE_CONSTANTS_ONE").is_some())
}

pub(super) fn forget() {
    BUILT.with(|held| held.borrow_mut().clear());
    SEEN.with(|held| *held.borrow_mut() = Default::default());
    UNLIKE.with(|unlike| unlike.set(false));
    LOOSE.with(|held| held.borrow_mut().clear());
    DIFFERS.with(|held| *held.borrow_mut() = None);
    UNCHANGED.with(|held| held.borrow_mut().clear());
    READ.with(|held| held.borrow_mut().clear());
    HOLDERS.with(|held| *held.borrow_mut() = None);
}

fn may_hold(class: &ClassDef) -> bool {
    class.kind.is_model()
}

/// Whether a constant given by a list, or by an element of one, is left
/// unread: `OXIDELICA_GIVEN_LISTS_UNREAD=1`, the old reading.
fn given_lists_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_GIVEN_LISTS_UNREAD").is_some())
}

/// Whether a class declares or inherits a constant that is a list.
fn has_a_list(registry: &HashMap<&str, &ClassDef>, class: &ClassDef, depth: usize) -> bool {
    class
        .components
        .iter()
        .any(|held| held.variability == Variability::Constant && !held.dimensions.is_empty())
        || depth <= MAX_DEPTH
            && class.extends.iter().any(|extend| {
                lookup(registry, &extend.base, &class.name, &class.imports)
                    .filter(|base| base.name != class.name)
                    .is_some_and(|base| has_a_list(registry, base, depth + 1))
            })
}

/// Whether a class declares or inherits a constant, of the name asked
/// or, with none asked, of any.
fn has_constant(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    name: Option<&str>,
    depth: usize,
) -> bool {
    let own = class.components.iter().find(|held| match name {
        Some(name) => held.name == name,
        None => held.variability == Variability::Constant,
    });
    if let Some(own) = own {
        return own.variability == Variability::Constant;
    }
    depth <= MAX_DEPTH
        && class.extends.iter().any(|extend| {
            lookup(registry, &extend.base, &class.name, &class.imports)
                .filter(|base| base.name != class.name)
                .is_some_and(|base| has_constant(registry, base, name, depth + 1))
        })
}

/// Asks something of the models that hold both a constant and a class.
fn of_holders<T>(
    registry: &HashMap<&str, &ClassDef>,
    ask: impl FnOnce(&HashSet<String>) -> T,
) -> T {
    if HOLDERS.with(|held| held.borrow().is_none()) {
        let mut found: HashSet<String> = registry
            .values()
            .filter_map(|inside| registry.get(inside.name.rsplit_once('.')?.0))
            .filter(|class| may_hold(class))
            .map(|class| class.name.clone())
            .collect();
        found.retain(|name| has_constant(registry, registry[name.as_str()], None, 0));
        HOLDERS.with(|held| *held.borrow_mut() = Some(found));
    }
    HOLDERS.with(|held| ask(held.borrow().as_ref().expect("filled above")))
}

/// The models holding a constant and a class that this class is, or
/// inherits, in an order of their own.
fn holders_of(registry: &HashMap<&str, &ClassDef>, class: &ClassDef) -> Vec<String> {
    of_holders(registry, |holders| {
        if class.extends.is_empty() {
            return holders.get(&class.name).cloned().into_iter().collect();
        }
        let mut found: Vec<String> = holders
            .iter()
            .filter(|holder| {
                **holder == class.name || inlining::descends_from(registry, &class.name, holder)
            })
            .cloned()
            .collect();
        found.sort();
        found
    })
}

/// The models holding a constant that a class of this name is written
/// inside.
fn holders_around(registry: &HashMap<&str, &ClassDef>, name: &str) -> Vec<String> {
    of_holders(registry, |holders| {
        let mut found = Vec::new();
        let mut at = name;
        while let Some((head, _)) = at.rsplit_once('.') {
            found.extend(holders.get(head).cloned());
            at = head;
        }
        found
    })
}

/// The path of the instance being built, where one that may hold a
/// constant is.
pub(super) fn path_here() -> Option<String> {
    BUILT.with(|held| held.borrow().last().map(|last| last.path.clone()))
}

/// Whether a class of this name is written inside a model that holds
/// constants.
pub(super) fn stands_in_a_model(registry: &HashMap<&str, &ClassDef>, name: &str) -> bool {
    !holders_around(registry, name).is_empty()
}

/// The constants a class declares or inherits, as they are written.
fn written_constants(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Vec<(String, Option<Expr>)> {
    let mut held = Vec::new();
    constants::gather_package_constants(registry, class, 0, &mut held);
    held.retain(|(name, _)| has_constant(registry, class, Some(name), 0));
    held
}

/// Whether a class leaves the constants of these models, which it is or
/// inherits, as they were written there.
fn leaves_unchanged(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    holders: &[String],
) -> bool {
    if holders.iter().all(|holder| *holder == class.name) {
        return true;
    }
    if let Some(known) = UNCHANGED.with(|held| held.borrow().get(&class.name).copied()) {
        return known;
    }
    let mine = written_constants(registry, class);
    let same = holders.iter().all(|holder| {
        written_constants(registry, registry[holder.as_str()])
            .iter()
            .all(|one| mine.contains(one))
    });
    UNCHANGED.with(|held| held.borrow_mut().insert(class.name.clone(), same));
    same
}

/// Which instances a question asked at these places is answered under,
/// as a table of answers keeps it: nothing where no constant of a model
/// can reach the answer, so that what is shared stays shared.
pub(super) fn world(registry: &HashMap<&str, &ClassDef>, places: &[&str]) -> String {
    if one_for_all() || SEEN.with(|seen| seen.borrow().1.is_empty()) {
        return String::new();
    }
    BUILT.with(|held| {
        let held = held.borrow();
        if let Some(last) = held.last().filter(|_| held.iter().any(|one| !one.plain)) {
            return format!("|{}@{}", last.class, last.path);
        }
        if places
            .iter()
            .all(|place| holders_around(registry, place).is_empty())
        {
            return String::new();
        }
        let classes: Vec<&str> = held.iter().map(|one| one.class.as_str()).collect();
        format!("|{}", classes.join("|"))
    })
}

/// A name the flat model gives a constant of a class, told apart from
/// the same constant of another instance where they may differ.
pub(super) fn name_here(name: String) -> String {
    if one_for_all() {
        return name;
    }
    BUILT.with(|held| {
        let held = held.borrow();
        match held.last() {
            Some(last) if !last.path.is_empty() && held.iter().any(|one| !one.plain) => {
                format!("{name}@{}", last.path)
            }
            _ => name,
        }
    })
}

/// Other instances standing in place of the ones being built, for as
/// long as this is held.
pub(super) struct Among(Stack);

impl Among {
    fn these(stack: Stack) -> Among {
        // What a body or an expression came to is remembered for the
        // instances that stood, and says nothing of these.
        inlining::Inlined::forget();
        Among(BUILT.with(|held| held.replace(stack)))
    }

    /// No instance at all, for an answer that is kept for all of them.
    pub(super) fn none() -> Option<Among> {
        (!one_for_all()).then(|| Among::these(Vec::new()))
    }
}

impl Drop for Among {
    fn drop(&mut self) {
        BUILT.with(|held| *held.borrow_mut() = std::mem::take(&mut self.0));
        inlining::Inlined::forget();
    }
}

/// Holds what an instance was given for as long as it is being built.
pub(super) struct BuildingModel(bool);

impl BuildingModel {
    /// Notes what the instance at `prefix` was given, and refuses it
    /// where something read already, or something it was handed from
    /// outside, means another value than this one gives.
    pub(super) fn of(
        registry: &HashMap<&str, &ClassDef>,
        class: &ClassDef,
        prefix: &str,
        env: &Env,
        acc: &Flat,
    ) -> Result<BuildingModel, String> {
        if unseen() || !may_hold(class) {
            return Ok(BuildingModel(false));
        }
        let holders = holders_of(registry, class);
        // A class nothing written inside reads still answers for its lists.
        if holders.is_empty() && (given_lists_unread() || !has_a_list(registry, class, 0)) {
            return Ok(BuildingModel(false));
        }
        let given: Vec<(String, Expr)> = env
            .overrides
            .iter()
            .filter(|(name, _)| !name.contains('.'))
            .filter(|(name, _)| one_for_all() || has_constant(registry, class, Some(name), 0))
            .map(|(name, value)| (name.clone(), with_constants(registry, value, acc)))
            .collect();
        if one_for_all() {
            agrees_with_the_read(registry, class, &given)?;
        }
        let (packages, unread) = match one_for_all() {
            true => (Vec::new(), Vec::new()),
            false => packages_given(registry, class, env.redeclares),
        };
        let path = prefix.trim_end_matches('.').to_string();
        let bare = given.is_empty() && packages.is_empty() && unread.is_empty();
        // A base given nothing is the instance already standing.
        let standing = BUILT.with(|held| {
            held.borrow().last().is_some_and(|last| {
                last.path == path && inlining::descends_from(registry, &last.class, &class.name)
            })
        });
        if bare && standing && !one_for_all() {
            return Ok(BuildingModel(false));
        }
        let plain = !one_for_all()
            && (holders.is_empty() || bare && leaves_unchanged(registry, class, &holders));
        BUILT.with(|held| {
            held.borrow_mut().push(Rc::new(Built {
                class: class.name.clone(),
                origin: prefix.trim_end_matches('.').to_string(),
                given,
                path,
                packages,
                unread,
                plain,
            }))
        });
        let building = BuildingModel(true);
        if !one_for_all() && !holders.is_empty() {
            nothing_handed_in_reads_another(registry, class, env)?;
            agrees_with_the_loose(registry, class)?;
        }
        Ok(building)
    }
}

impl Drop for BuildingModel {
    fn drop(&mut self) {
        if self.0 {
            BUILT.with(|held| held.borrow_mut().pop());
            // What an expression came to in this instance is no answer
            // for the one around it.
            if UNLIKE.with(Cell::get) {
                arrays::EXPANDED.with(|held| held.borrow_mut().clear());
            }
        }
    }
}

/// The packages this instance was given in place of its own that its
/// constants are written on: by what they stand for now, and the names
/// of those given with values that are not followed here.
fn packages_given(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    redeclares: &[Redeclare],
) -> (Vec<(String, String)>, Vec<String>) {
    let (mut packages, mut unread) = (Vec::new(), Vec::new());
    let mut given = redeclares
        .iter()
        .filter(|one| one.class_level && !one.name.contains('.'))
        .peekable();
    if given.peek().is_none() {
        return (packages, unread);
    }
    let mut heads: HashSet<String> = HashSet::new();
    for (_, value) in written_constants(registry, class) {
        let Some(value) = value else { continue };
        value.for_each(&mut |inner| {
            if let Expr::Ref(name) | Expr::Call(name, _) = inner {
                heads.extend(name.split_once('.').map(|(head, _)| head.to_string()));
            }
        });
    }
    for one in given.filter(|one| heads.contains(&one.name)) {
        let known = |(name, _): &(String, String)| *name == one.name;
        if packages.iter().any(known) || unread.contains(&one.name) {
            continue;
        }
        match one.modifiers.is_empty() && one.inside.is_empty() {
            true => packages.push((one.name.clone(), one.type_name.clone())),
            false => unread.push(one.name.clone()),
        }
    }
    (packages, unread)
}

/// Refuses an instance whose constant is not worth what the classes
/// written beside it have read already.
fn agrees_with_the_read(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    given: &[(String, Expr)],
) -> Result<(), String> {
    let read: Vec<_> = READ.with(|held| {
        let held = held.borrow();
        held.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    });
    for ((holder, name), was) in read {
        if !inlining::descends_from(registry, &class.name, &holder) {
            continue;
        }
        let now = worth(registry, class, given, &[], &name, 0);
        if now != was {
            return Err(two_values(&holder, &name, was.as_ref(), now.as_ref()));
        }
    }
    Ok(())
}

/// Notes the instances now standing, and refuses the innermost where a
/// constant was read with none standing as something else.
fn agrees_with_the_loose(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    let stack = BUILT.with(|held| held.borrow().clone());
    let mut key = String::new();
    for one in &stack {
        key.push_str(&format!(
            "{}{:?}{:?}{:?}|",
            one.class, one.given, one.packages, one.unread
        ));
    }
    if stack.iter().any(|one| !one.plain) {
        UNLIKE.with(|unlike| unlike.set(true));
    }
    let new = SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        let new = seen.0.insert(key);
        if new {
            seen.1.push(stack);
        }
        new
    });
    if !new {
        return Ok(());
    }
    let mut loose: Vec<_> = LOOSE.with(|held| {
        let held = held.borrow();
        held.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    });
    loose.sort_by(|a, b| a.0.cmp(&b.0));
    for ((holder, name), was) in loose {
        if !inlining::descends_from(registry, &class.name, &holder) {
            continue;
        }
        let now = constant_of_model(registry, registry[holder.as_str()], &name, 0).flatten();
        if now.as_ref() != Some(&was) {
            return Err(two_values(&holder, &name, Some(&was), now.as_ref()));
        }
    }
    Ok(())
}

/// Refuses an instance handed a function call or a class that is written
/// inside a model it is an instance of itself, `N n(p = f(1))` written
/// in another `N`: what was handed means the constants out there, and
/// would be read with the ones in here.
fn nothing_handed_in_reads_another(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    env: &Env,
) -> Result<(), String> {
    let mut handed: Vec<String> = Vec::new();
    for (_, value) in env.overrides {
        value.for_each(&mut |inner| {
            let (Expr::Call(name, _) | Expr::Ref(name)) = inner else {
                return;
            };
            let find = |name: &str| lookup(registry, name, &class.name, &class.imports);
            if let Some(found) = find(name).filter(|found| found.kind == ClassKind::Function) {
                handed.push(found.name.clone());
                let head = name.rsplit_once('.').and_then(|(head, _)| find(head));
                handed.extend(head.map(|head| format!("{}.", head.name)));
            }
        });
    }
    for one in env.redeclares {
        handed.push(one.type_name.clone());
        handed.extend(one.through.clone());
    }
    let mut around: Vec<String> = handed
        .iter()
        .flat_map(|name| holders_around(registry, name))
        .filter(|holder| inlining::descends_from(registry, &class.name, holder))
        .collect();
    around.sort();
    around.dedup();
    if around.is_empty() {
        return Ok(());
    }
    let mut outside = BUILT.with(|held| held.borrow().clone());
    outside.pop();
    for holder in around {
        let holder = registry[holder.as_str()];
        for (name, _) in written_constants(registry, holder) {
            let now = constant_of_model(registry, holder, &name, 0).flatten();
            let was = {
                let _outside = Among::these(outside.clone());
                match nearest(registry, holder) {
                    Some(_) => constant_of_model(registry, holder, &name, 0).flatten(),
                    None => worth(registry, holder, &[], &[], &name, 0),
                }
            };
            if was != now {
                return Err(two_values(&holder.name, &name, was.as_ref(), now.as_ref()));
            }
        }
    }
    Ok(())
}

fn two_values(holder: &str, name: &str, was: Option<&Expr>, now: Option<&Expr>) -> String {
    format!(
        "constant `{name}` of `{holder}` is {} in one instance and {} in another, \
         and a class written inside `{holder}` reads it",
        said(was),
        said(now)
    )
}

/// A value from the class above with the constants of the instances it
/// names put in, `N n(c = 2*k)`. A parameter is left by name: a
/// constant may not be given one (4.5).
fn with_constants(registry: &HashMap<&str, &ClassDef>, value: &Expr, acc: &Flat) -> Expr {
    let mut known = HashMap::new();
    value.for_each(&mut |inner| {
        let Expr::Ref(path) = inner else { return };
        let (origin, name) = path.rsplit_once('.').unwrap_or(("", path));
        let is_constant = acc
            .instances
            .get(origin)
            .and_then(|class| registry.get(class.as_str()))
            .is_some_and(|class| has_constant(registry, class, Some(name), 0));
        if !is_constant {
            return;
        }
        if let Some(worth) = acc.const_values.get(path) {
            known.insert(path.clone(), Expr::Number(*worth));
        } else if let Some(list) = list_of_an_instance(registry, origin, name) {
            known.insert(path.clone(), list);
        }
    });
    let value = substitute_refs(value, &known);
    match given_lists_unread() {
        true => value,
        false => constants::elements_read(&value, &[], &HashMap::new()).unwrap_or(value),
    }
}

/// A constant list of an instance being built, with what the instance
/// was given in it. Its elements are declared where it stands in the
/// class, which may be after the one asking.
fn list_of_an_instance(
    registry: &HashMap<&str, &ClassDef>,
    origin: &str,
    name: &str,
) -> Option<Expr> {
    if given_lists_unread() {
        return None;
    }
    let (class, given) = BUILT.with(|held| {
        held.borrow()
            .iter()
            .rev()
            .filter(|one| one.origin == origin)
            .find_map(|one| {
                let class = *registry.get(one.class.as_str())?;
                has_constant(registry, class, Some(name), 0)
                    .then(|| (one.class.clone(), one.given.clone()))
            })
    })?;
    worth(
        registry,
        registry.get(class.as_str())?,
        &given,
        &[],
        name,
        0,
    )
    .filter(|value| matches!(value, Expr::Array(_)))
}

/// A value as a refusal names it.
fn said(value: Option<&Expr>) -> String {
    match value {
        Some(Expr::Number(value)) => value.to_string(),
        Some(Expr::Array(items)) => {
            let items: Vec<String> = items.iter().map(|item| said(Some(item))).collect();
            format!("{{{}}}", items.join(", "))
        }
        _ => "no number".to_string(),
    }
}

/// A number, or a list of them, once every name in it is known.
fn spelt_out(value: &Expr, known: &HashMap<String, f64>) -> Option<Expr> {
    match value {
        Expr::Array(items) => items
            .iter()
            .map(|item| spelt_out(item, known))
            .collect::<Option<Vec<_>>>()
            .map(Expr::Array),
        Expr::MatrixRows(rows) => rows
            .iter()
            .map(|row| spelt_out(&Expr::Array(row.clone()), known))
            .collect::<Option<Vec<_>>>()
            .map(Expr::Array),
        one => const_eval(one, known).map(Expr::Number),
    }
}

/// What a constant comes to in an instance given these values.
fn worth(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    given: &[(String, Expr)],
    packages: &[(String, String)],
    name: &str,
    depth: usize,
) -> Option<Expr> {
    let mut held = written_constants(registry, class);
    let mut imports = packages.to_vec();
    imports.extend(class.imports.iter().cloned());
    let mut found: HashMap<String, Expr> = HashMap::new();
    // A value from outside is written in the names of the class above,
    // and only a number of it is read here.
    held.retain(|(name, _)| match given.iter().find(|(n, _)| n == name) {
        Some((_, value)) => {
            if let Some(value) = spelt_out(value, &HashMap::new()) {
                found.insert(name.clone(), value);
            }
            false
        }
        None => true,
    });
    let mut whole = held.clone();
    let lists = found.iter().filter(|(_, v)| matches!(v, Expr::Array(_)));
    whole.extend(lists.map(|(name, value)| (name.clone(), Some(value.clone()))));
    let shadow: Vec<String> = held.iter().map(|(name, _)| name.clone()).collect();
    let shadow: Vec<&str> = shadow.iter().map(String::as_str).collect();
    loop {
        let before = found.len();
        let numbers: HashMap<String, f64> = found
            .iter()
            .filter_map(|(name, value)| match value {
                Expr::Number(value) => Some((name.clone(), *value)),
                _ => None,
            })
            .collect();
        for (name, value) in &held {
            if found.contains_key(name) {
                continue;
            }
            let Some(value) = value else { continue };
            let element = constants::elements_read(value, &whole, &numbers);
            let value = element.as_ref().unwrap_or(value);
            let value = spelt_out(value, &numbers).or_else(|| {
                let settled = constants::substitute_deeper(
                    &substitute_refs(value, &found),
                    registry,
                    &class.name,
                    &imports,
                    &shadow,
                    depth + 1,
                );
                spelt_out(&settled, &numbers).or_else(|| {
                    constants::built_from_the_gathering(&settled, &|n| numbers.get(n).copied())
                })
            });
            if let Some(value) = value {
                found.insert(name.clone(), value);
            }
        }
        if found.contains_key(name) || found.len() == before {
            return found.remove(name);
        }
    }
}

/// What a constant of a model is worth to a class written inside it:
/// nothing where the model has no such constant, and `Some(None)` where
/// it has one that comes to no number.
pub(super) fn constant_of_model(
    registry: &HashMap<&str, &ClassDef>,
    holder: &ClassDef,
    name: &str,
    depth: usize,
) -> Option<Option<Expr>> {
    if !declares(registry, holder, name) {
        return hides(registry, holder, name).then_some(None);
    }
    if depth > constants::MAX_CONSTANT_DEPTH {
        return Some(None);
    }
    let now = match nearest(registry, holder) {
        Some(one) => {
            let class = registry.get(one.class.as_str())?;
            match reads_one_of(registry, class, &one.unread, &one.given, name) {
                true => None,
                false => worth(registry, class, &one.given, &one.packages, name, depth),
            }
        }
        None if !one_for_all() => return Some(agreed_on(registry, holder, name, depth)),
        None => worth(registry, holder, &[], &[], name, depth),
    };
    if !one_for_all() || !super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        return Some(now);
    }
    let key = (holder.name.clone(), name.to_string());
    let was = READ.with(|held| held.borrow_mut().entry(key).or_insert(now.clone()).clone());
    Some(if was == now { now } else { None })
}

/// The innermost instance being built that is one of this model.
fn nearest(registry: &HashMap<&str, &ClassDef>, holder: &ClassDef) -> Option<Rc<Built>> {
    BUILT.with(|held| {
        held.borrow()
            .iter()
            .rev()
            .find(|one| inlining::descends_from(registry, &one.class, &holder.name))
            .cloned()
    })
}

/// Whether a constant is written, itself or through another, on a
/// package whose replacement is not followed.
fn reads_one_of(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    unread: &[String],
    given: &[(String, Expr)],
    name: &str,
) -> bool {
    if unread.is_empty() {
        return false;
    }
    let held = written_constants(registry, class);
    let mut wanted = vec![name.to_string()];
    let mut at = 0;
    while at < wanted.len() {
        let one = wanted[at].clone();
        at += 1;
        if unread.contains(&one) {
            return true;
        }
        if given.iter().any(|(name, _)| *name == one) {
            continue;
        }
        let Some((_, Some(value))) = held.iter().find(|(name, _)| *name == one) else {
            continue;
        };
        value.for_each(&mut |inner| {
            if let Expr::Ref(name) | Expr::Call(name, _) = inner {
                let head = name.split('.').next().unwrap_or(name).to_string();
                if !wanted.contains(&head) {
                    wanted.push(head);
                }
            }
        });
    }
    false
}

/// Refuses a model that asked for a constant its instances differ on
/// where none of them stood. The name was left bare there, and a
/// variable of the model may go by the same one.
pub(super) fn every_loose_reading_agrees() -> Result<(), String> {
    DIFFERS
        .with(|held| held.borrow().clone())
        .map_or(Ok(()), Err)
}

/// What a constant is worth where no instance of its model stands: what
/// every instance built so far makes of it, and nothing where two of
/// them differ. An instance built later is held to the answer.
fn agreed_on(
    registry: &HashMap<&str, &ClassDef>,
    holder: &ClassDef,
    name: &str,
    depth: usize,
) -> Option<Expr> {
    if !super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        return worth(registry, holder, &[], &[], name, depth);
    }
    let key = (holder.name.clone(), name.to_string());
    if let Some(known) = LOOSE.with(|held| held.borrow().get(&key).cloned()) {
        return Some(known);
    }
    let seen: Vec<Stack> = SEEN.with(|seen| {
        let of_the_model = |stack: &&Stack| {
            stack
                .last()
                .is_some_and(|one| inlining::descends_from(registry, &one.class, &holder.name))
        };
        seen.borrow()
            .1
            .iter()
            .filter(of_the_model)
            .cloned()
            .collect()
    });
    let mut found: Option<Expr> = None;
    for stack in &seen {
        let _among = Among::these(stack.clone());
        let now = constant_of_model(registry, holder, name, depth).flatten()?;
        if found.as_ref().is_some_and(|was| *was != now) {
            let why = two_values(&holder.name, name, found.as_ref(), Some(&now));
            DIFFERS.with(|held| {
                held.borrow_mut().get_or_insert(why);
            });
            return None;
        }
        found = Some(now);
    }
    let found = match seen.is_empty() {
        true => worth(registry, holder, &[], &[], name, depth)?,
        false => found?,
    };
    LOOSE.with(|held| held.borrow_mut().insert(key, found.clone()));
    Some(found)
}

/// Whether a record constant named without a path is one a model
/// declares nearer than the package further out: no value is read for
/// it here, and the package's would be another record's.
pub(super) fn holds_the_record(
    registry: &HashMap<&str, &ClassDef>,
    holder: &ClassDef,
    name: &str,
) -> bool {
    !one_for_all() && declares(registry, holder, name) || hides(registry, holder, name)
}

/// Whether a variable of a model stands before what the packages further
/// out call by the same name (5.3.1): `O.N.Q` reading `c` finds the `c`
/// of `O.N`, and one that is no `constant` may not be read from inside.
/// The walk went past it to the constant of `O`, without a word.
/// `OXIDELICA_ENCLOSING_VARIABLES_PASSED=1` is the old reading.
pub(super) fn hides(registry: &HashMap<&str, &ClassDef>, holder: &ClassDef, name: &str) -> bool {
    static PASSED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let passed =
        *PASSED.get_or_init(|| std::env::var_os("OXIDELICA_ENCLOSING_VARIABLES_PASSED").is_some());
    if passed || unseen() || !may_hold(holder) {
        return false;
    }
    let mut found = None;
    restrictions::with_bases(registry, holder, 0, &mut |step| {
        let own = step.components.iter().find(|held| held.name == name);
        found = found.or(own.map(|held| held.variability != Variability::Constant));
    });
    found.unwrap_or(false)
}

/// The same for the head of `N1.k`, which stops at the nearest `N1` and
/// is read in nothing else (5.3.2): a variable `N1` of a model stands
/// before a package `N1` further out.
/// `OXIDELICA_ENCLOSING_HEADS_PASSED=1` is the old reading.
pub(super) fn a_variable_stands_before(
    registry: &HashMap<&str, &ClassDef>,
    head: &str,
    scope: &str,
) -> bool {
    static PASSED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let mut inside = scope;
    while let Some((holder, _)) = inside.rsplit_once('.') {
        inside = holder;
        let Some(class) = registry.get(holder).filter(|class| may_hold(class)) else {
            continue;
        };
        if hides(registry, class, head) {
            return !*PASSED
                .get_or_init(|| std::env::var_os("OXIDELICA_ENCLOSING_HEADS_PASSED").is_some());
        }
        if registry.contains_key(format!("{holder}.{head}").as_str()) {
            return false;
        }
    }
    false
}

/// Whether a model has a constant of this name for the classes written
/// inside it.
pub(super) fn declares(registry: &HashMap<&str, &ClassDef>, holder: &ClassDef, name: &str) -> bool {
    !unseen() && may_hold(holder) && has_constant(registry, holder, Some(name), 0)
}
