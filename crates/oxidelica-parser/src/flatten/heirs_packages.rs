//! The packages an heir reads with constants of its own.
//!
//! `replaceable package S = P0(k = 2*c)` stands in a package `L`, and the
//! `c` on the right is the one of the class around `S` (7.2). For `package
//! X extends L(c = 5)` that class is `X`, and `X.S.k` is ten. Read by its
//! name `X.S` is the class `L.S`, whose surroundings are those of `L`, so
//! `k` came out with the `c` of `L`: a wrong number without a word. A
//! package is never built, so nothing further on can put that right, and
//! the heir is given a package of its own here, `X.S extends L.S(k = 2*c)`,
//! which stands where the value has to be read.
//!
//! Only a value that names something the heir changes is written over again.

use super::*;
use std::cell::RefCell;
use std::collections::HashSet;

/// Whether the values stay those of the package they were written in:
/// `OXIDELICA_HEIRS_PACKAGES_UNREAD=1`, as before.
fn unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_HEIRS_PACKAGES_UNREAD").is_some())
}

/// Whether only the packages right inside the base are asked:
/// `OXIDELICA_HEIRS_PACKAGES_ONE_STOREY=1`.
fn one_storey() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(|| std::env::var_os("OXIDELICA_HEIRS_PACKAGES_ONE_STOREY").is_some())
}

thread_local! {
    /// The packages an heir was given one of its own for, in the model
    /// being flattened.
    static CHANGED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());

    /// The packages made here, by the names they were given.
    static MADE: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Whether some heir reads this package with constants of its own, so that
/// a name written under it depends on the package it was asked through,
/// `replaceable` or not.
pub(super) fn changed_by_an_heir(package: &str) -> bool {
    CHANGED.with(|held| held.borrow().contains(package))
}

/// Whether a package was made here for an heir, and is written nowhere.
pub(super) fn made_for_an_heir(package: &str) -> bool {
    !one_storey() && written_nowhere(package)
}

/// The same, whichever way the packages are read.
pub(super) fn written_nowhere(package: &str) -> bool {
    MADE.with(|held| held.borrow().contains(package))
}

/// What a short name written in `holder` stands for, where it is not the
/// name itself.
pub(super) fn second_name<'a>(
    registry: &HashMap<&str, &'a ClassDef>,
    holder: &str,
    name: &str,
) -> Option<&'a str> {
    let class = registry
        .get(holder)
        .filter(|class| class.kind == ClassKind::Package)?;
    class
        .class_aliases
        .iter()
        .find(|alias| alias.name == name && !alias.redeclaration)
        .map(|alias| alias.target.as_str())
        .filter(|target| head(target) != name && !unread())
}

fn head(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Whether an expression names any of these.
fn names_one_of(value: &Expr, names: &HashSet<&str>) -> bool {
    let mut found = false;
    value.for_each(&mut |inner| {
        found |= matches!(inner, Expr::Ref(named) if names.contains(head(named)));
    });
    found
}

/// The classes above one, nearest first, each with the names of the
/// classes that something below it puts in the place of its own.
struct Above<'a> {
    class: &'a ClassDef,
    replaced: HashSet<&'a str>,
}

fn above<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    held_in: &HashMap<&'a str, Vec<&'a ClassDef>>,
    class: &'a ClassDef,
    replaced: &HashSet<&'a str>,
    depth: usize,
    out: &mut Vec<Above<'a>>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        let Some(base) = lookup(registry, &extend.base, &class.name, &class.imports)
            .filter(|base| base.name != class.name)
        else {
            continue;
        };
        let mut replaced = replaced.clone();
        replaced.extend(extend.redeclares.iter().map(|r| head(&r.name)));
        replaced.extend(class.class_aliases.iter().map(|alias| alias.name.as_str()));
        let own = held_in.get(class.name.as_str()).into_iter().flatten();
        replaced.extend(own.filter_map(|held| held.name.rsplit('.').next()));
        out.push(Above {
            class: base,
            replaced: replaced.clone(),
        });
        above(registry, held_in, base, &replaced, depth + 1, out);
    }
}

/// What a class says its constants are, in its body and in its clauses.
fn said(class: &ClassDef) -> impl Iterator<Item = (&str, Option<&Expr>)> {
    let own = class
        .components
        .iter()
        .map(|held| (held.name.as_str(), held.binding.as_ref()));
    let given = class
        .extends
        .iter()
        .flat_map(|extend| &extend.modifiers)
        .map(|(name, value)| (head(name), Some(value)));
    own.chain(given)
}

/// A constant written on one the heir changes changes with it.
fn with_what_follows<'a>(over: &[Above<'a>], changed: &mut HashSet<&'a str>) {
    loop {
        let before = changed.len();
        for base in over {
            for (name, value) in said(base.class) {
                if value.is_some_and(|value| names_one_of(value, changed)) {
                    changed.insert(name);
                }
            }
        }
        if changed.len() == before {
            return;
        }
    }
}

/// A value written in `holder`, for a reader that inherits what `holder`
/// holds and stands somewhere else: a constant from further out is named by
/// its whole path. Names of classes are written out by the gathering.
fn from_elsewhere(
    registry: &HashMap<&str, &ClassDef>,
    holder: &ClassDef,
    inherited: &HashSet<&str>,
    value: &Expr,
) -> Expr {
    let mut known: HashMap<String, Expr> = HashMap::new();
    value.for_each(&mut |inner| {
        let Expr::Ref(named) = inner else { return };
        if inherited.contains(head(named)) {
            return;
        }
        let mut path = holder.name.as_str();
        while let Some((around, _)) = path.rsplit_once('.') {
            path = around;
            let declares = registry.get(around).is_some_and(|class| {
                class.kind == ClassKind::Package
                    && class.components.iter().any(|held| held.name == head(named))
            });
            if declares {
                known.insert(named.clone(), Expr::Ref(format!("{around}.{named}")));
                return;
            }
        }
    });
    let whole = constants::written_whole(registry, holder, value);
    match known.is_empty() {
        true => whole,
        false => substitute_refs(&whole, &known),
    }
}

fn short_of(package: &ClassDef) -> &str {
    package.name.rsplit('.').next().unwrap_or(&package.name)
}

/// What a package gives in its clauses, for a reader in the heir.
fn rewritten(
    registry: &HashMap<&str, &ClassDef>,
    holder: &ClassDef,
    inherited: &HashSet<&str>,
    package: &ClassDef,
    wanted: impl Fn(&Expr) -> bool,
) -> Vec<(String, Expr)> {
    package
        .extends
        .iter()
        .flat_map(|extend| &extend.modifiers)
        .filter(|(_, value)| wanted(value))
        .map(|(name, value)| {
            let value = from_elsewhere(registry, holder, inherited, value);
            (name.clone(), value)
        })
        .collect()
}

/// The package of the heir that stands for an inherited one.
fn own_of(
    heir: &str,
    package: &ClassDef,
    base: String,
    modifiers: Vec<(String, Expr)>,
) -> ClassDef {
    ClassDef {
        kind: ClassKind::Package,
        name: format!("{heir}.{}", short_of(package)),
        replaceable: package.replaceable,
        protected: package.protected,
        constraint: package.constraint.clone(),
        written_short: true,
        extends: vec![Extend {
            base,
            modifiers,
            final_modifiers: package
                .extends
                .iter()
                .flat_map(|extend| extend.final_modifiers.clone())
                .collect(),
            redeclares: Vec::new(),
            broken: Vec::new(),
            from_base: false,
            protected: false,
        }],
        ..ClassDef::empty()
    }
}

/// The same for what stands further down: `S` inside a package `N` of `L`
/// reads the `c` of `L` as well, so the heir is given an `N` of its own to
/// hold the `S`. A name that `N` has itself is not the one the heir changes.
struct Deeper<'a, 'b> {
    registry: &'b HashMap<&'a str, &'a ClassDef>,
    held_in: &'b HashMap<&'a str, Vec<&'a ClassDef>>,
    inherited: &'b HashSet<&'a str>,
}

impl<'a> Deeper<'a, '_> {
    fn made(
        &self,
        around: &ClassDef,
        heir: &str,
        changed: &HashSet<&str>,
        depth: usize,
    ) -> Vec<(&'a ClassDef, ClassDef)> {
        let mut over = Vec::new();
        above(
            self.registry,
            self.held_in,
            around,
            &HashSet::new(),
            0,
            &mut over,
        );
        let mut changed = changed.clone();
        for class in over.iter().map(|base| base.class).chain([around]) {
            for held in &class.components {
                changed.remove(held.name.as_str());
            }
        }
        let mut made = Vec::new();
        if depth > MAX_DEPTH || changed.is_empty() {
            return made;
        }
        let held = self.held_in.get(around.name.as_str()).into_iter().flatten();
        for package in held.copied().filter(|held| held.kind == ClassKind::Package) {
            let modifiers = rewritten(self.registry, around, self.inherited, package, |value| {
                names_one_of(value, &changed)
            });
            let name = format!("{heir}.{}", short_of(package));
            let below = self.made(package, &name, &changed, depth + 1);
            if !modifiers.is_empty() || !below.is_empty() {
                let own = own_of(heir, package, package.name.clone(), modifiers);
                made.push((package, own));
                made.extend(below);
            }
        }
        made
    }
}

/// The packages made for the heirs. Empty for a library where nothing an
/// heir changes is read by a package it inherits.
pub(super) fn made_for(classes: &[ClassDef]) -> Vec<ClassDef> {
    let mut changed = HashSet::new();
    let made = written_again(classes, &mut changed);
    CHANGED.with(|held| *held.borrow_mut() = changed);
    MADE.with(|held| *held.borrow_mut() = made.iter().map(|own| own.name.clone()).collect());
    made
}

fn written_again(classes: &[ClassDef], stood_for: &mut HashSet<String>) -> Vec<ClassDef> {
    let reads = |class: &ClassDef| {
        class.kind == ClassKind::Package
            && class.extends.iter().any(|extend| {
                extend.modifiers.iter().any(|(_, value)| {
                    let mut names = false;
                    value.for_each(&mut |inner| names |= matches!(inner, Expr::Ref(_)));
                    names
                })
            })
    };
    if unread() || !classes.iter().any(reads) {
        return Vec::new();
    }
    let registry: HashMap<&str, &ClassDef> = classes.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut held_in: HashMap<&str, Vec<&ClassDef>> = HashMap::new();
    for class in classes {
        if let Some((holder, _)) = class.name.rsplit_once('.') {
            held_in.entry(holder).or_default().push(class);
        }
    }
    // Every package with one that reads somewhere below it.
    let mut holders: HashSet<&str> = HashSet::new();
    for class in classes.iter().filter(|class| reads(class)) {
        let mut inside = class.name.as_str();
        while let Some((holder, _)) = inside.rsplit_once('.') {
            holders.insert(holder);
            inside = holder;
        }
    }
    let mut made = Vec::new();
    for heir in classes {
        if heir.kind != ClassKind::Package || heir.extends.is_empty() {
            continue;
        }
        let mut changed: HashSet<&str> = said(heir).map(|(name, _)| name).collect();
        if changed.is_empty() && (one_storey() || holders.is_empty()) {
            continue;
        }
        let mut over = Vec::new();
        above(&registry, &held_in, heir, &HashSet::new(), 0, &mut over);
        let worth_asking = over.iter().any(|base| {
            let held = held_in.get(base.class.name.as_str()).into_iter().flatten();
            held.copied().any(reads) || holders.contains(base.class.name.as_str())
        });
        if !worth_asking {
            continue;
        }
        let own = changed.clone();
        with_what_follows(&over, &mut changed);
        let inherited: HashSet<&str> = over
            .iter()
            .flat_map(|base| base.class.components.iter())
            .map(|held| held.name.as_str())
            .collect();
        let mut given_here: HashSet<&str> = HashSet::new();
        for base in &over {
            let held = held_in.get(base.class.name.as_str()).into_iter().flatten();
            for package in held.copied().filter(|package| reads(package)) {
                let short = short_of(package);
                if base.replaced.contains(short) || given_here.contains(short) {
                    continue;
                }
                let modifiers = rewritten(&registry, base.class, &inherited, package, |value| {
                    names_one_of(value, &changed)
                });
                if !modifiers.is_empty() {
                    given_here.insert(short);
                    stood_for.insert(package.name.clone());
                    made.push(own_of(&heir.name, package, package.name.clone(), modifiers));
                }
            }
        }
        let deeper = Deeper {
            registry: &registry,
            held_in: &held_in,
            inherited: &inherited,
        };
        for base in over.iter().filter(|_| !one_storey()) {
            if !holders.contains(base.class.name.as_str()) {
                continue;
            }
            // `W extends X` and says nothing, but its `N` is the one of `X`.
            let mut changed = own.clone();
            for between in &over {
                let mut further = Vec::new();
                above(
                    &registry,
                    &held_in,
                    between.class,
                    &HashSet::new(),
                    0,
                    &mut further,
                );
                if further
                    .iter()
                    .any(|found| found.class.name == base.class.name)
                {
                    changed.extend(said(between.class).map(|(name, _)| name));
                }
            }
            with_what_follows(&over, &mut changed);
            let held = held_in.get(base.class.name.as_str()).into_iter().flatten();
            for package in held.copied().filter(|held| held.kind == ClassKind::Package) {
                let short = short_of(package);
                if base.replaced.contains(short) || given_here.contains(short) {
                    continue;
                }
                let name = format!("{}.{short}", heir.name);
                let below = deeper.made(package, &name, &changed, 0);
                if below.is_empty() {
                    continue;
                }
                given_here.insert(short);
                stood_for.insert(package.name.clone());
                made.push(own_of(
                    &heir.name,
                    package,
                    package.name.clone(),
                    Vec::new(),
                ));
                for (stands_for, own) in below {
                    stood_for.insert(stands_for.name.clone());
                    made.push(own);
                }
            }
        }
        // `package Q = S` stands for the `S` of the heir as well.
        loop {
            let before = given_here.len();
            for base in &over {
                let held = held_in.get(base.class.name.as_str()).into_iter().flatten();
                for package in held.copied().filter(|package| package.written_short) {
                    let short = short_of(package);
                    let [only] = package.extends.as_slice() else {
                        continue;
                    };
                    if base.replaced.contains(short)
                        || given_here.contains(short)
                        || !given_here.contains(only.base.as_str())
                    {
                        continue;
                    }
                    given_here.insert(short);
                    stood_for.insert(package.name.clone());
                    let modifiers = rewritten(&registry, base.class, &inherited, package, |_| true);
                    let of = format!("{}.{}", heir.name, only.base);
                    made.push(own_of(&heir.name, package, of, modifiers));
                }
            }
            if given_here.len() == before {
                break;
            }
        }
    }
    made
}
