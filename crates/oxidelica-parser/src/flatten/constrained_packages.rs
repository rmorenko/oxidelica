//! What a `constrainedby` gives a package put in the place of another.
//!
//! `replaceable package Q = P0 constrainedby P0(k = 6)` gives the 6 to
//! whatever package takes the place of `Q` (7.3.2). A model is given such
//! a value as it is built, and a package is never built: its constants are
//! read by its name. So the replacement is made a package of its own,
//! `extends N(k = 6)`, beside the declaration whose clause it is, since the
//! 6 is written in the names of that class. The redeclaration then names
//! that one.
//!
//! Where a redeclaration cannot be followed before the model is built,
//! nothing is made, and [`left_over`] refuses it: the value of `N` itself
//! would be a wrong one.

use super::*;

/// The classes made here, and the ones whose redeclarations name them.
#[derive(Default)]
struct Made {
    packages: Vec<ClassDef>,
    changed: Vec<ClassDef>,
}

/// The mark in the name of a package made here.
const MARK: &str = "$constrained";

/// Whether a class of this name was made here.
pub(super) fn is_made(name: &str) -> bool {
    name.contains(MARK)
}

/// Whether what a package held in a package is given is left unread:
/// `OXIDELICA_HELD_PACKAGES_UNGIVEN=1`, as before.
fn held_packages_ungiven() -> bool {
    static UNGIVEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNGIVEN.get_or_init(|| std::env::var_os("OXIDELICA_HELD_PACKAGES_UNGIVEN").is_some())
}

/// What a declaration that may be redeclared says of itself.
struct Declared<'a> {
    owner: &'a ClassDef,
    replaceable: bool,
    gives: &'a [(String, Expr)],
}

/// What a class held in a package gives whatever takes its place. A
/// `replaceable package Q = P0` is a second name in a model, and a class
/// of its own in a package.
fn given_by(class: &ClassDef) -> &[(String, Expr)] {
    match &class.constraint {
        Some(constraint) if class.kind == ClassKind::Package && !held_packages_ungiven() => {
            &constraint.modifiers
        }
        _ => &[],
    }
}

/// The declaration a redeclaration replaces, with the class that wrote it.
fn declared<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &'a ClassDef,
    name: &str,
    depth: usize,
) -> Option<Declared<'a>> {
    let own = class.class_aliases.iter().find(|a| a.name == name);
    if let Some(alias) = own.filter(|a| !a.redeclaration) {
        return Some(Declared {
            owner: class,
            replaceable: alias.replaceable,
            gives: &alias.constraint_modifiers,
        });
    }
    if let Some(held) = registry
        .get(format!("{}.{name}", class.name).as_str())
        .filter(|held| held.replaceable && !held_packages_ungiven())
    {
        return Some(Declared {
            owner: class,
            replaceable: true,
            gives: given_by(held),
        });
    }
    if depth > MAX_DEPTH {
        return None;
    }
    class.extends.iter().find_map(|extend| {
        let base = lookup(registry, &extend.base, &class.name, &class.imports)
            .filter(|base| base.name != class.name)?;
        declared(registry, base, name, depth + 1)
    })
}

/// The class of a component, through the bases.
fn class_of_component<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &'a ClassDef,
    name: &str,
    depth: usize,
) -> Option<&'a ClassDef> {
    if let Some(held) = class.components.iter().find(|c| c.name == name) {
        return lookup(registry, &held.type_name, &class.name, &class.imports);
    }
    if depth > MAX_DEPTH {
        return None;
    }
    class.extends.iter().find_map(|extend| {
        let base = lookup(registry, &extend.base, &class.name, &class.imports)
            .filter(|base| base.name != class.name)?;
        class_of_component(registry, base, name, depth + 1)
    })
}

/// Whether the class already says what it gives this constant, having been
/// written short in the very redeclaration.
fn says_itself(class: &ClassDef, name: &str) -> bool {
    (class.name.contains(MARK) || class.name.contains("$redeclared"))
        && class
            .extends
            .iter()
            .any(|extend| extend.modifiers.iter().any(|(known, _)| known == name))
}

/// What a package is given by a `constrainedby` and does not hold yet, if
/// anything: its name for the refusal.
pub(super) fn left_over<'a>(
    registry: &HashMap<&str, &ClassDef>,
    package: &str,
    given: &'a [(String, Expr)],
) -> Option<&'a str> {
    if given.is_empty() || crate::parser::redeclared_packages_forget() {
        return None;
    }
    let class = registry
        .get(package)
        .filter(|class| class.kind == ClassKind::Package)?;
    given
        .iter()
        .map(|(name, _)| name.as_str())
        .find(|name| !says_itself(class, name))
}

impl Made {
    /// Follows the redeclarations written in `scope` on something of the
    /// class `of`. Answers whether any was changed.
    fn follow(
        &mut self,
        registry: &HashMap<&str, &ClassDef>,
        scope: &ClassDef,
        of: &ClassDef,
        redeclares: &mut [Redeclare],
        depth: usize,
    ) -> bool {
        let mut changed = false;
        for redeclare in redeclares.iter_mut().filter(|_| depth <= MAX_DEPTH) {
            let mut path: Vec<&str> = redeclare.name.split('.').collect();
            let Some(name) = path.pop().map(str::to_string) else {
                continue;
            };
            let holder = path.iter().try_fold(of, |class, step| {
                class_of_component(registry, class, step, 0)
            });
            let new = lookup(registry, &redeclare.type_name, &scope.name, &scope.imports);
            let (Some(holder), Some(new)) = (holder, new) else {
                continue;
            };
            changed |= self.follow(registry, scope, new, &mut redeclare.inside, depth + 1);
            if !redeclare.class_level {
                continue;
            }
            if let Some(held) =
                self.held_to(registry, scope, holder, &name, &redeclare.type_name, new)
            {
                redeclare.type_name = held;
                changed = true;
            }
        }
        changed
    }

    /// The package a replacement becomes under the `constrainedby` of what
    /// it replaces, where that gives it anything it does not say itself.
    fn held_to(
        &mut self,
        registry: &HashMap<&str, &ClassDef>,
        scope: &ClassDef,
        holder: &ClassDef,
        name: &str,
        written: &str,
        new: &ClassDef,
    ) -> Option<String> {
        if new.kind != ClassKind::Package {
            return None;
        }
        let old = declared(registry, holder, name, 0)?;
        let given: Vec<(String, Expr)> = old
            .gives
            .iter()
            .filter(|(name, _)| !says_itself(new, name))
            .cloned()
            .collect();
        // A name that may itself be redeclared is not known before the
        // model is built.
        let head = written.split('.').next().unwrap_or(written);
        if given.is_empty()
            || declared(registry, scope, head, 0).is_some_and(|named| named.replaceable)
        {
            return None;
        }
        let minted = format!("{}.{name}{MARK}{}", old.owner.name, self.packages.len());
        self.packages.push(ClassDef {
            kind: ClassKind::Package,
            name: minted.clone(),
            written_short: true,
            extends: vec![Extend {
                base: new.name.clone(),
                modifiers: given,
                final_modifiers: Vec::new(),
                redeclares: Vec::new(),
                broken: Vec::new(),
                from_base: false,
                protected: false,
            }],
            ..ClassDef::empty()
        });
        Some(minted)
    }

    /// `redeclare package Q = N;` in the body of a package is a class of
    /// that package, so what it is given goes on its own clause.
    fn put_in_its_place(&mut self, registry: &HashMap<&str, &ClassDef>, class: &ClassDef) {
        if class.kind != ClassKind::Package {
            return;
        }
        let Some((home, name)) = class.name.rsplit_once('.') else {
            return;
        };
        let Some(home) = registry.get(home).filter(|home| !home.extends.is_empty()) else {
            return;
        };
        let old = home.extends.iter().find_map(|extend| {
            let base = lookup(registry, &extend.base, &home.name, &home.imports)
                .filter(|base| base.name != home.name)?;
            declared(registry, base, name, 0)
        });
        let Some(old) = old else {
            return;
        };
        let short = match class.extends.as_slice() {
            [only] if class.written_short => Some(only),
            _ => None,
        };
        let own = |name: &str| {
            short.is_some_and(|only| only.modifiers.iter().any(|(known, _)| known == name))
        };
        let given: Vec<(String, Expr)> = old
            .gives
            .iter()
            .filter(|(name, _)| !own(name))
            .cloned()
            .collect();
        if given.is_empty() {
            return;
        }
        // The values are written in the names of the class whose clause it
        // is, so they are given there. A package written short is built on
        // that one, and one written whole reads its values from it.
        let base = match short {
            Some(only) => lookup(registry, &only.base, &home.name, &home.imports)
                .map(|base| base.name.clone()),
            None => Some(format!("{}.{name}", old.owner.name)),
        };
        let Some(base) = base else {
            return;
        };
        let minted = format!("{}.{name}{MARK}{}", old.owner.name, self.packages.len());
        let mut copy = class.clone();
        match short {
            Some(_) => copy.extends[0].base = minted.clone(),
            None => {
                for (name, _) in &given {
                    let value = Expr::Ref(format!("{minted}.{name}"));
                    if let Some(held) = copy.components.iter_mut().find(|c| c.name == *name) {
                        held.binding = Some(value);
                    } else if let Some(extend) = copy.extends.first_mut() {
                        extend.modifiers.retain(|(known, _)| known != name);
                        extend.modifiers.push((name.clone(), value));
                    }
                }
            }
        }
        self.packages.push(ClassDef {
            kind: ClassKind::Package,
            name: minted,
            written_short: true,
            extends: vec![Extend {
                base,
                modifiers: given,
                final_modifiers: Vec::new(),
                redeclares: Vec::new(),
                broken: Vec::new(),
                from_base: false,
                protected: false,
            }],
            ..ClassDef::empty()
        });
        self.changed.push(copy);
    }

    fn read(&mut self, registry: &HashMap<&str, &ClassDef>, class: &ClassDef) {
        let has_any = !class.extends.iter().all(|e| e.redeclares.is_empty())
            || !class.components.iter().all(|c| c.redeclares.is_empty())
            || class
                .class_aliases
                .iter()
                .any(|a| a.redeclaration || !a.redeclares.is_empty());
        if !has_any {
            return;
        }
        let mut copy = class.clone();
        let mut changed = false;
        let of = |name: &str| lookup(registry, name, &class.name, &class.imports);
        for extend in &mut copy.extends {
            if let Some(base) = of(&extend.base) {
                changed |= self.follow(registry, class, base, &mut extend.redeclares, 0);
            }
        }
        for component in &mut copy.components {
            if component.redeclares.is_empty() {
                continue;
            }
            if let Some(held) = of(&component.type_name) {
                changed |= self.follow(registry, class, held, &mut component.redeclares, 0);
            }
        }
        for alias in &mut copy.class_aliases {
            let Some(target) = of(&alias.target) else {
                continue;
            };
            changed |= self.follow(registry, class, target, &mut alias.redeclares, 0);
            if alias.redeclaration {
                if let Some(held) =
                    self.held_to(registry, class, class, &alias.name, &alias.target, target)
                {
                    alias.target = held;
                    changed = true;
                }
            }
        }
        if changed {
            self.changed.push(copy);
        }
    }
}

/// The classes to be read over the ones written: the packages made for a
/// `constrainedby`, and the classes whose redeclarations name them. Empty
/// for every library that gives a package nothing there.
pub(super) fn made_for(classes: &[ClassDef]) -> Vec<ClassDef> {
    let any = classes.iter().any(|class| {
        class.replaceable && !given_by(class).is_empty()
            || class
                .class_aliases
                .iter()
                .any(|alias| alias.replaceable && !alias.constraint_modifiers.is_empty())
    });
    if !any || crate::parser::redeclared_packages_forget() {
        return Vec::new();
    }
    let registry: HashMap<&str, &ClassDef> = classes.iter().map(|c| (c.name.as_str(), c)).collect();
    let gives_a_package = classes.iter().any(|class| {
        class.replaceable && !given_by(class).is_empty()
            || class.class_aliases.iter().any(|alias| {
                alias.replaceable
                    && !alias.constraint_modifiers.is_empty()
                    && lookup(&registry, &alias.target, &class.name, &class.imports)
                        .is_some_and(|target| target.kind == ClassKind::Package)
            })
    });
    if !gives_a_package {
        return Vec::new();
    }
    let mut made = Made::default();
    for class in classes {
        made.put_in_its_place(&registry, class);
        made.read(&registry, class);
    }
    made.packages.append(&mut made.changed);
    made.packages
}
