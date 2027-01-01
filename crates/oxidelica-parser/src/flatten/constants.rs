//! What a constant of a class is worth, where the name of one is
//! written somewhere that has to know: a dimension, a condition, a
//! loop bound.
//!
//! A constant may be declared in the class, in a package around it, or
//! brought in by an import, and the value may be a number, an array,
//! or a name for another constant. What is found is remembered while
//! one registry stands.
//!
//! Carved out of `names` unchanged.

use super::*;
use std::cell::RefCell;

/// How far a constant may reach through others before this gives up.
/// A chain of a few is ordinary; a longer one is a sign of a circle.
pub(super) const MAX_CONSTANT_DEPTH: usize = 8;

/// Value of a constant declared inside a class: `Constants.pi`.
///
/// Package constants are compile-time values, so a reference to one is
/// replaced by its number before any prefixing happens - otherwise the
/// dotted name would be mistaken for a component of the instance.
/// `depth` counts how many constants deep the question already is: one
/// may be built on another, and on one of another package.
pub(super) fn class_constant_at(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<f64> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let (class_path, member) = name.rsplit_once('.')?;
    let Some(class) = lookup(registry, class_path, scope, imports) else {
        // The head is not a class: it may be a record-valued constant,
        // and the tail one of its fields. `Basic.Constants.R_s` where
        // `Constants` is a `constant FundamentalConstants` whose fields
        // are given by a modifier list, `R_s = 287.117` among them.
        // The air model's density iteration reads its gas constant this
        // way, and left unread the whole `while` stays symbolic and the
        // media parameter is refused.
        return record_constant_field(registry, class_path, member, scope, imports, depth);
    };
    // And one of an inherited package is read with the constants of the
    // package that inherits it.
    let _through = inlining::path_through(class_path, class, registry, scope, imports)
        .and_then(|path| inlining::AskedAs::under(path.rsplit_once('.')?.0));
    let _number = _through.as_ref().map(|_| SettlingParameter::now());
    // An enumeration literal is the position it was declared at.
    if let Some(index) = class.enumeration.iter().position(|l| l == member) {
        return Some(index as f64 + 1.0);
    }
    // A package's constants are its own and every base's: `extends`
    // brings the inherited ones into the same namespace, so `Derived.k`
    // reads a `k` that `Base` declared.
    let mut constants: Vec<(String, Option<Expr>)> = Vec::new();
    gather_package_constants(registry, class, 0, &mut constants);
    if !constants.iter().any(|(n, _)| n == member) {
        // The class the head resolved to has no such member, and a
        // record constant of the scope may still be called that. The
        // NASA gas data writes `R_s = R_NASA_2002/Air.MM` beside a
        // record constant named `Air`, and `Modelica.Media.Air` is a
        // package of the same name one branch over - so the head
        // resolved, answered nothing, and the gas constant of every
        // ideal gas was lost to a namesake. A class that resolves is
        // asked first, as it always was; only its silence sends the
        // question on.
        return match own_siblings_off() {
            true => None,
            false => record_constant_field(registry, class_path, member, scope, imports, depth),
        };
    }
    // A constant may be built on one of another package - the standard
    // library's `eps` is the machine's - and on the operators a library
    // has given a place in its tree. Both are settled in the binding
    // before it is asked for a number, and the depth counter is what
    // stops two packages naming each other from going round for ever.
    // The fixpoint first, over the bindings as they were written.
    // Nearly every constant of a package is arithmetic over its
    // siblings and settles without any substitution at all - and
    // substituting walks a binding whole and writes out every call in
    // it, which over a medium's basket is an IF97 chain per asking.
    // So the dear step is taken only for the names the cheap round
    // left unsettled, and only when the one asked for is among them.
    let settle = |constants: &[(String, Option<Expr>)]| -> HashMap<String, f64> {
        let mut values: HashMap<String, f64> = HashMap::new();
        loop {
            let mut progress = false;
            for (name, binding) in constants {
                if values.contains_key(name) {
                    continue;
                }
                if let Some(value) = binding.as_ref().and_then(|expr| {
                    const_eval(expr, &values)
                        .or_else(|| measured_constant(expr, constants, &values))
                        .or_else(|| const_eval(&elements_read(expr, constants, &values)?, &values))
                }) {
                    values.insert(name.clone(), value);
                    progress = true;
                }
            }
            if !progress {
                return values;
            }
        }
    };
    if let Some(answer) = settle(&constants).get(member).copied() {
        return Some(answer);
    }
    // What the cheap round did settle, as numbers a binding can be
    // written in terms of. A constant whose binding is a call the
    // arithmetic round cannot fold - `h_default = enthalpy_pTX(p, T)`,
    // whose body iterates - still has arguments that are siblings the
    // round did settle: `p_default`, `T_default`. Folded into the call
    // before it is walked, the body runs on numbers and comes to one;
    // left as names, the call reaches the flat model with bare
    // arguments nothing out there declares. The names are only the
    // package's own settled constants, so this puts back what scope
    // alone would have found had the arithmetic reached it.
    let settled_numbers: HashMap<String, Expr> = settle(&constants)
        .into_iter()
        .map(|(name, value)| (name, Expr::Number(value)))
        .collect();
    let constants: Vec<(String, Option<Expr>)> = constants
        .into_iter()
        .map(|(name, binding)| {
            let binding = binding.map(|expr| {
                let expr = substitute_refs(&expr, &settled_numbers);
                substitute_at(
                    &expr,
                    registry,
                    &class.name,
                    &class.imports,
                    &[],
                    depth + 1,
                    true,
                )
            });
            (name, binding)
        })
        .collect();
    // How long a constant array of the same package is, for the
    // constants that are written as a measurement of one. A medium
    // counts its trace substances as `size(extraPropertiesNames, 1)`,
    // and the names are a constant array with a value of its own -
    // `fill("", 0)` where there are none. Nothing else can answer that
    // length: the array is a constant of a package rather than a
    // declaration anywhere near what it sizes.
    // Constants of one package may build on each other, so resolve the
    // whole set to a fixpoint before reading the one asked for.
    settle(&constants).get(member).copied()
}

/// A field of a record-valued constant, read from the modifier list
/// that gives the record its value.
///
/// `constant FundamentalConstants Constants(R_s = 287.117, MM = ...)`
/// is how the air model writes its gas constants: a record component
/// with `constant` variability whose fields are set by modifiers
/// rather than by an equation. Reading `Constants.R_s` asks a class
/// named `Constants`, which is not one - it is a component - so the
/// ordinary constant road bails. This one takes the head apart into
/// the package that holds the component and the component's own name,
/// finds it there, and reads the field off its modifiers. A field the
/// modifier list does not mention may still have a default on the
/// record's own declaration, so that is the second place looked.
fn record_constant_field(
    registry: &HashMap<&str, &ClassDef>,
    path: &str,
    field: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<f64> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    // A sibling constant of the same package is named bare: a package
    // writes `constant Real d = ref.p` beside `constant St ref`, and
    // `ref` carries no path at all. Splitting on a dot gives up there,
    // which is what kept a record constant's field unreadable whenever
    // the record was a sibling rather than something with a head. So
    // where there is no dot the owner is looked for among the packages
    // the question was asked inside - and only packages, because what a
    // model holds is a component of the flat model and belongs to it:
    // a `parameter Pair L0(d = 2)` of a model must reach the run as
    // `gap.L0.d`, not as the digit the modifier happened to say.
    let (owner, component) = match path.rsplit_once('.') {
        Some((owner_path, component_name)) => {
            let Some(owner) = lookup(registry, owner_path, scope, imports) else {
                return field_further_down(registry, path, field, scope, imports, depth);
            };
            // A name with a head may be a parameter as well: the run
            // is not asked to give a value to a package's own.
            let held = declared_record(registry, owner, component_name, false)?;
            (owner, held)
        }
        // A name with no path is only answered for a constant: a
        // parameter of a package is still something the run may be
        // asked to give a value to.
        None => enclosing_record_constant(registry, path, scope)?,
    };
    // A list of records has a field in each of them, and no one value.
    if !component.dimensions.is_empty() && !record_rows_unread() {
        return None;
    }
    let component = &component;
    // The value the modifier list gives the field, worked out under
    // the package that holds the record: `R_s = 287.117` is a literal,
    // but a field may be written on another constant of the same
    // package, and that is where its name means something.
    let read = |expr: &Expr| {
        let settled = substitute_at(
            expr,
            registry,
            &owner.name,
            &owner.imports,
            &[],
            depth + 1,
            true,
        );
        const_eval(&settled, &HashMap::new())
    };
    let of_the_declaration = component
        .modifiers
        .iter()
        .find(|(name, _)| name == field)
        // What is written further out has the last word.
        .filter(|_| !record_overrides::written_over(registry, owner, &component.name, 0));
    if let Some((_, value)) = of_the_declaration {
        if let Some(number) = read(value) {
            return Some(number);
        }
    }
    // What the record was given as a whole, rather than field by
    // field. A medium writes `extends PartialLinearFluid(state =
    // setState_pT(p, T))`, and that value belongs to the `extends`
    // list rather than to the declaration the walk found - the
    // declaration is the interface's, and says nothing. The scalar
    // road already reads those modifiers when it gathers a package's
    // constants, so the same gathering answers here, and the field is
    // taken from the constructor the binding comes to.
    if let Some(number) = record_binding_field(registry, owner, &component.name, field, depth) {
        return Some(number);
    }
    // A field the value did not mention may carry a default on the
    // record's own declaration: `record FundamentalConstants Real
    // R_bar = 8.31 ... end` gives one where a medium leaves it out.
    let record = lookup(registry, &component.type_name, &owner.name, &owner.imports)?;
    let declared = record
        .components
        .iter()
        .find(|c| c.name == field)?
        .binding
        .as_ref()?;
    read(&default_of_a_constant(
        registry, owner, component, record, declared,
    ))
}

/// Whether a field of a record inside a record constant is left unread:
/// `OXIDELICA_RECORDS_INSIDE_UNREAD=1`, the old reading.
fn records_inside_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_RECORDS_INSIDE_UNREAD").is_some())
}

thread_local! {
    /// The names the constants of a class type go by, while the registry
    /// stands.
    pub(super) static RECORD_CONSTANTS: RefCell<Option<std::collections::HashSet<String>>> =
        const { RefCell::new(None) };
}

/// Whether anything in the registry could be the constant a path names.
///
/// Nearly every path that asks is of a component of the model, `mp.p` of
/// a transistor, and a search for its constant walks out of every package
/// around the function that reads it. The name alone says there is none.
fn names_a_record_constant(registry: &HashMap<&str, &ClassDef>, path: &str) -> bool {
    let name = path.rsplit('.').next().unwrap_or(path);
    RECORD_CONSTANTS.with(|held| {
        held.borrow_mut()
            .get_or_insert_with(|| {
                registry
                    .values()
                    .flat_map(|class| &class.components)
                    .filter(|held| {
                        held.variability == Variability::Constant
                            && !super::is_primitive(&held.type_name)
                    })
                    .map(|held| held.name.clone())
                    .collect()
            })
            .contains(name)
    })
}

/// A field of a record that is itself a field of a record constant,
/// `A.o.i.x`: the constant is `A.o`, and the rest is walked through its
/// value one field at a time.
fn field_further_down(
    registry: &HashMap<&str, &ClassDef>,
    path: &str,
    field: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<f64> {
    if records_inside_unread() {
        return None;
    }
    let (owner, held, below) = path.rmatch_indices('.').find_map(|(at, _)| {
        let (constant, below) = (&path[..at], &path[at + 1..]);
        if !names_a_record_constant(registry, constant) {
            return None;
        }
        let (owner, held) = match constant.rsplit_once('.') {
            Some((holder, name)) => {
                let owner = lookup(registry, holder, scope, imports)?;
                (owner, declared_record(registry, owner, name, true)?)
            }
            None => enclosing_record_constant(registry, constant, scope)?,
        };
        Some((owner, held, below))
    })?;
    if !held.dimensions.is_empty() {
        return None;
    }
    let mut record = lookup(registry, &held.type_name, &owner.name, &owner.imports)
        .filter(|of| of.kind == ClassKind::Record)?;
    let mut constants = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let mut value = constants
        .into_iter()
        .find(|(known, _)| *known == held.name)
        .and_then(|(_, value)| value);
    let mut parts = below.split('.').chain(std::iter::once(field)).peekable();
    while let Some(part) = parts.next() {
        let members = super::record_fields::record_components(registry, record, 0);
        let member = members.iter().find(|member| member.name == part)?;
        let mut given: HashMap<String, Expr> = HashMap::new();
        match &value {
            None => {}
            Some(Expr::Call(called, args)) => {
                lookup(registry, called, &owner.name, &owner.imports)
                    .filter(|of| of.kind == ClassKind::Record)?;
                for (at, arg) in args.iter().enumerate() {
                    match arg {
                        Expr::NamedArg(name, value) => {
                            given.insert(name.clone(), value.as_ref().clone());
                        }
                        by_place => {
                            given.insert(members.get(at)?.name.clone(), by_place.clone());
                        }
                    }
                }
            }
            Some(Expr::Ref(other)) => {
                given.insert(part.to_string(), Expr::Ref(format!("{other}.{part}")));
            }
            Some(_) => return None,
        }
        value = match given.get(part) {
            Some(value) => Some(value.clone()),
            None => {
                let declared = member
                    .binding
                    .clone()
                    .or_else(|| written_by_modifiers(registry, record, member));
                declared.map(|own| {
                    arrays::in_the_records_terms(&own, record, &members, registry, &given)
                })
            }
        };
        if parts.peek().is_some() {
            record = lookup(registry, &member.type_name, &record.name, &record.imports)
                .filter(|of| of.kind == ClassKind::Record)?;
        }
    }
    let settled = substitute_at(
        &value?,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        depth + 1,
        true,
    );
    const_eval(&settled, &HashMap::new())
}

/// The default of a field of a record constant, read by what the
/// constant gives the fields beside it: see `in_the_records_terms`.
fn default_of_a_constant(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    component: &Component,
    record: &ClassDef,
    declared: &Expr,
) -> Expr {
    if arrays::defaults_read_outside() {
        return declared.clone();
    }
    let held = super::record_fields::record_components(registry, record, 0);
    let mut given: HashMap<String, Expr> = HashMap::new();
    if held
        .iter()
        .any(|member| arrays::names_a_member(declared, &member.name))
    {
        let mut constants = Vec::new();
        gather_package_constants(registry, owner, 0, &mut constants);
        let binding = constants
            .into_iter()
            .find(|(known, _)| *known == component.name)
            .and_then(|(_, held)| held);
        if let Some(Expr::Call(_, args)) = binding {
            for (at, arg) in args.into_iter().enumerate() {
                match arg {
                    Expr::NamedArg(name, value) => {
                        given.insert(name, value.as_ref().clone());
                    }
                    by_place => {
                        if let Some(member) = held.get(at) {
                            given.insert(member.name.clone(), by_place);
                        }
                    }
                }
            }
        }
    }
    if record_overrides::parts_forget() {
        return arrays::in_the_records_terms(declared, record, &held, registry, &given);
    }
    // A record inside may be given its value by modifiers alone.
    for member in &held {
        if member.binding.is_none() && !given.contains_key(&member.name) {
            if let Some(own) = written_by_modifiers(registry, record, member) {
                let own = arrays::in_the_records_terms(&own, record, &held, registry, &given);
                given.insert(member.name.clone(), own);
            }
        }
    }
    let value = arrays::in_the_records_terms(declared, record, &held, registry, &given);
    fields_taken(registry, owner, &value)
}

/// A value with the fields it takes of constructors read out of them.
fn fields_taken(registry: &HashMap<&str, &ClassDef>, writer: &ClassDef, value: &Expr) -> Expr {
    let value = value.map_children(&mut |child| fields_taken(registry, writer, child));
    match &value {
        Expr::Member(of, field) if matches!(of.as_ref(), Expr::Call(..)) => {
            field_of_a_value(registry, writer, of, field).unwrap_or(value)
        }
        _ => value,
    }
}

/// A field of a record constant whose value was written as a whole,
/// as the binding of the constant rather than a modifier on it.
///
/// `constant ThermodynamicState state = setState_pT(reference_p,
/// reference_T)` is how a linear fluid says where its reference
/// numbers come from, and a medium may say it in its `extends` rather
/// than in a declaration. The gathering is what knows both, so the
/// binding is taken from there, settled under the package that holds
/// it, and the field read off whatever it came to.
fn record_binding_field(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    name: &str,
    field: &str,
    depth: usize,
) -> Option<f64> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let mut constants: Vec<(String, Option<Expr>)> = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let binding = constants
        .iter()
        .find(|(known, _)| known == name)
        .and_then(|(_, held)| held.clone())?;
    // A record constant may be given the value of another record
    // constant outright: every NASA ideal gas writes `data =
    // Common.SingleGasesData.N2`, a name and not a constructor. The
    // field wanted is then that other record's field, and asking for
    // it by its whole name is the same question one level along. Taken
    // before the settling below, because settling a record-valued name
    // has nothing to fold and answers with the name it started from.
    if let Expr::Ref(named) = &binding {
        if let Some(number) = class_constant_at(
            registry,
            &format!("{named}.{field}"),
            &owner.name,
            &owner.imports,
            depth + 1,
        ) {
            return Some(number);
        }
    }
    let settled = substitute_at(
        &binding,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        depth + 1,
        true,
    );
    // A record comes to a constructor call, and the field is one of
    // its named arguments: `State(p = 101325, T = 298.15)`. Anything
    // else is a shape this has no way to take a field of, and saying
    // so is better than guessing at a position.
    let Expr::Call(called, args) = &settled else {
        return None;
    };
    let named = args.iter().find_map(|arg| match arg {
        Expr::NamedArg(name, value) if name == field => Some(value.as_ref().clone()),
        _ => None,
    });
    // Given in order, a record's own constructor takes exactly its
    // fields in the order the record declares them: `constant Complex
    // j = Complex(0, 1)` of the complex library. That is not a guess at
    // a position, it is what the language says the position is - but
    // only for a record's constructor, every argument in order, and as
    // many as the record has fields. A function standing in the same
    // place is not read this way.
    let wanted = match named {
        Some(value) => value,
        None => {
            if args.iter().any(|arg| matches!(arg, Expr::NamedArg(..)))
                || std::env::var_os("OXIDELICA_NO_POSITIONAL_RECORD_CONSTANTS").is_some()
            {
                return None;
            }
            let record = lookup(registry, called, &owner.name, &owner.imports)
                .filter(|of| of.kind == ClassKind::Record)?;
            let fields = record_fields_of(registry, record, 0);
            // Fewer than the fields leaves the last ones to their
            // declarations.
            if fields.len() != args.len()
                && (record_overrides::unread() || fields.len() < args.len())
            {
                return None;
            }
            let place = fields.iter().position(|known| known == field)?;
            args.get(place)?.clone()
        }
    };
    const_eval(&wanted, &HashMap::new())
}

/// A component of a class that could hold a record constant, looked
/// for under the class itself before under everything it extends.
///
/// The ordering is the whole of this function's reason for being.
/// Gathering a class's inherited components allocates a vector of
/// every component of every base, and this is asked of every dotted
/// name in a library whose head is not a class - which is most names
/// that are not classes at all. So the free question goes first: does
/// the class declare the name itself. The dear one is asked only of a
/// class that extends something, which alone can hide a declaration in
/// a base - and that is how a medium comes by the state its reference
/// constants are read from.
fn declared_record(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    name: &str,
    constant_only: bool,
) -> Option<Component> {
    let wanted = |c: &Component| {
        c.name == name
            && if constant_only {
                c.variability == Variability::Constant
            } else {
                matches!(
                    c.variability,
                    Variability::Constant | Variability::Parameter
                )
            }
    };
    if let Some(held) = owner.components.iter().find(|c| wanted(c)) {
        return Some(held.clone());
    }
    if owner.extends.is_empty() {
        return None;
    }
    super::inlining::with_inherited_components(owner, registry)
        .into_iter()
        .find(wanted)
}

/// The package a bare record constant is declared by, with the
/// declaration: the class the question was asked under, or a package it
/// is written inside.
///
/// `constant Real d = ref.p` names its sibling without a path, and
/// nothing in the name says which class holds it. The walk is the same
/// one [`enclosing_constant_at`] makes for a scalar - out through the
/// packages the scope is written inside - and it stops at the first
/// that declares a constant of the name, inherited ones included.
fn enclosing_record_constant<'a>(
    registry: &HashMap<&str, &'a ClassDef>,
    name: &str,
    scope: &str,
) -> Option<(&'a ClassDef, Component)> {
    let mut prefix = scope;
    loop {
        if prefix != scope
            && registry
                .get(prefix)
                .is_some_and(|of| super::enclosing_models::holds_the_record(registry, of, name))
        {
            return None;
        }
        if let Some(owner) = registry
            .get(prefix)
            .filter(|owner| owner.kind == ClassKind::Package)
        {
            // Nothing above declares it, and a medium is the one place
            // that would: `constant ThermodynamicState state` belongs
            // to whichever medium extended the interface, and the
            // interface the body is written in says nothing about it.
            // The walk outwards cannot reach downwards, so the mark the
            // flattener already carries is asked - the same road
            // `asked_as_constant` takes for a scalar, here for a record.
            //
            // The medium first, where the mark names one. The interface
            // declares the name and leaves it empty for whoever extends
            // it to fill - `constant ThermodynamicState state` of a
            // linear fluid - so answering from the interface is
            // answering with the blank, and the blank looks exactly
            // like an answer. One text, two gatherings, the same shape
            // the scalar road already guards against.
            if let Some(under) = super::inlining::asked_as_package(registry, &owner.name) {
                if let Some(medium) = registry.get(under.as_str()) {
                    if let Some(held) = declared_record(registry, medium, name, true) {
                        return Some((medium, held));
                    }
                }
            }
            if let Some(held) = declared_record(registry, owner, name, true) {
                return Some((owner, held));
            }
        }
        prefix = prefix.rsplit_once('.')?.0;
    }
}

/// Whether an element of a list is left unread in the value of another
/// constant: `OXIDELICA_LIST_ELEMENTS_UNREAD=1`, the old reading.
fn list_elements_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_LIST_ELEMENTS_UNREAD").is_some())
}

/// A constant's value with the elements it takes of the lists beside it
/// put in, `constant Real k = c[2]`, or nothing where it takes none.
pub(super) fn elements_read(
    value: &Expr,
    constants: &[(String, Option<Expr>)],
    values: &HashMap<String, f64>,
) -> Option<Expr> {
    let mut takes = false;
    value.for_each(&mut |inner| takes |= matches!(inner, Expr::Index(..)));
    if !takes || list_elements_unread() {
        return None;
    }
    fn read(
        value: &Expr,
        constants: &[(String, Option<Expr>)],
        values: &HashMap<String, f64>,
    ) -> Option<Expr> {
        let Expr::Index(of, subscripts) = value else {
            return None;
        };
        let mut held = match &**of {
            Expr::Ref(name) => {
                let (_, held) = constants.iter().find(|(known, _)| known == name)?;
                held.clone()?
            }
            // The list itself, where the name was read already.
            list => list.clone(),
        };
        for subscript in subscripts {
            let items = match held {
                Expr::Array(items) => items,
                Expr::MatrixRows(rows) => rows.into_iter().map(Expr::Array).collect(),
                _ => return None,
            };
            let subscript = put_in(&ends_at(subscript, items.len()), constants, values);
            let at = const_eval(&subscript, values).filter(|at| at.fract() == 0.0 && *at >= 1.0)?;
            held = items.into_iter().nth(at as usize - 1)?;
        }
        Some(held)
    }
    fn put_in(
        value: &Expr,
        constants: &[(String, Option<Expr>)],
        values: &HashMap<String, f64>,
    ) -> Expr {
        read(value, constants, values)
            .unwrap_or_else(|| value.map_children(&mut |child| put_in(child, constants, values)))
    }
    Some(put_in(value, constants, values))
}

/// A subscript with `end` said as the length it stands for.
fn ends_at(subscript: &Expr, length: usize) -> Expr {
    match subscript {
        Expr::EndSubscript => Expr::Number(length as f64),
        // The `end` of an inner subscript belongs to the inner list.
        Expr::Index(..) => subscript.clone(),
        other => other.map_children(&mut |child| ends_at(child, length)),
    }
}

/// A constant written as the length of another constant of the same
/// package, worked out.
///
/// A medium counts its trace substances as `size(extraPropertiesNames,
/// 1)`, and the names are a constant array with a value of its own -
/// `fill("", 0)` where there are none. Nothing else can answer that
/// length: the array is a constant of a package rather than a
/// declaration anywhere near what it sizes.
pub(super) fn measured_constant(
    expr: &Expr,
    constants: &[(String, Option<Expr>)],
    values: &HashMap<String, f64>,
) -> Option<f64> {
    let Expr::Call(called, args) = expr else {
        return None;
    };
    if called != "size" || args.len() != 2 {
        return None;
    }
    let Expr::Ref(named) = &args[0] else {
        return None;
    };
    let axis = const_eval(&args[1], values)? as usize - 1;
    let held = constants
        .iter()
        .find(|(name, _)| name == named)?
        .1
        .as_ref()?;
    array_length(held, axis).map(|length| length as f64)
}

/// How many elements a constant value has along one axis, where that
/// can be told by looking: an array written out, or a `fill` and a
/// `zeros` and an `ones`, which is how an empty one is usually said.
pub(super) fn array_length(expr: &Expr, axis: usize) -> Option<i64> {
    let stated = match expr {
        Expr::Array(items) if axis == 0 => return Some(items.len() as i64),
        // `fill(what, n, m)` says its lengths after the value it
        // repeats; `zeros(n)` and `ones(n)` say theirs outright.
        Expr::Call(name, args) if name == "fill" => args.get(axis + 1)?,
        Expr::Call(name, args) if matches!(name.as_str(), "zeros" | "ones") => args.get(axis)?,
        _ => return None,
    };
    let length = const_eval(stated, &HashMap::new())?;
    (length.fract() == 0.0 && length >= 0.0).then_some(length as i64)
}

/// A class constant whose value could not be reduced to a number,
/// handed back as its binding with the sibling constants folded in.
///
/// A medium's `h_default = specificEnthalpy_pTX(p_default, T_default,
/// X_default)` has a body that iterates, so the constant road cannot
/// make a number of it. While a parameter is being settled, though,
/// there is a run behind the value that can walk the call - so it is
/// handed the binding, with `p_default`/`T_default` folded to their
/// numbers, rather than a bare name nothing declares. The arguments
/// are folded here because the call reaches the parameter under a scope
/// where the medium's own constants are out of view.
fn class_constant_binding_at(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let (class_path, member) = name.rsplit_once('.')?;
    let class = lookup(registry, class_path, scope, imports)?;
    let mut constants: Vec<(String, Option<Expr>)> = Vec::new();
    gather_package_constants(registry, class, 0, &mut constants);
    let binding = constants
        .iter()
        .find(|(n, _)| n == member)
        .and_then(|(_, binding)| binding.clone())?;
    // Only a call is worth handing on: a name or a number the ordinary
    // roads already answered, and anything else this pass has no
    // environment to make sense of. A call under a subscript is still
    // a call - the media ask a body for a whole property vector and
    // take one field of it, `waterBaseProp_pT(p, T, 0)[5]` - and read
    // as "not a call" that constant travels as a bare name.
    let reaches_a_call = match &binding {
        Expr::Call(..) => true,
        Expr::Index(base, _) => matches!(base.as_ref(), Expr::Call(..)),
        _ => false,
    };
    if !reaches_a_call {
        return None;
    }
    // The sibling constants the round did settle, as numbers to fold
    // into the call's arguments, the same way [`class_constant_at`]
    // does before it walks a body. Left as names the arguments reach
    // the run bare and it cannot evaluate them.
    let settled_numbers: HashMap<String, Expr> = {
        let mut values: HashMap<String, f64> = HashMap::new();
        loop {
            let mut progress = false;
            for (other, other_binding) in &constants {
                if values.contains_key(other) {
                    continue;
                }
                if let Some(value) = other_binding.as_ref().and_then(|expr| {
                    const_eval(expr, &values)
                        .or_else(|| measured_constant(expr, &constants, &values))
                }) {
                    values.insert(other.clone(), value);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        values
            .into_iter()
            .map(|(n, v)| (n, Expr::Number(v)))
            .collect()
    };
    let binding = substitute_refs(&binding, &settled_numbers);
    // Inside a constant's own binding a number is the whole of what is
    // wanted, exactly as it is inside a parameter's: nothing here will
    // read `T_default` for its unit, and left standing it reaches the
    // run as a name nothing declares. So the arguments are worked out
    // under the same mark a settling parameter works under, whichever
    // road the asking came down.
    let _settling = SettlingParameter::now();
    Some(substitute_at(
        &binding,
        registry,
        &class.name,
        &class.imports,
        &[],
        depth + 1,
        true,
    ))
}

/// A class constant that is an array rather than a number: the
/// multibody world states its axis colours as `Types.Defaults
/// .FrameColor`, a constant vector of three, and a name that comes to
/// a vector is not one [`class_constant_at`] can answer. Left
/// unanswered the name travels into the flat model with the instance
/// path stuck on the front - `world.Modelica.Mechanics.MultiBody
/// .Types.Defaults.FrameColor` - which nothing declares.
pub(super) fn class_constant_array_at(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let (class_path, member) = name.rsplit_once('.')?;
    let class = lookup(registry, class_path, scope, imports)?;
    let mut constants: Vec<(String, Option<Expr>)> = Vec::new();
    gather_package_constants(registry, class, 0, &mut constants);
    let binding = constants
        .iter()
        .find(|(n, _)| n == member)
        .and_then(|(_, binding)| binding.clone())?;
    // A constant written on another of the same package - `X_default
    // = reference_X` - is that other one, and the gathering knows
    // what each of them came to here. Substituting by scope alone
    // would ask the interface, where the name has no value.
    let binding = match &binding {
        Expr::Ref(other) => constants
            .iter()
            .find(|(n, _)| n == other)
            .and_then(|(_, held)| held.clone())
            .unwrap_or(binding),
        _ => binding,
    };
    let binding = substitute_at(
        &binding,
        registry,
        &class.name,
        &class.imports,
        &[],
        depth + 1,
        true,
    );
    // A value written out as an array is taken, and so is a record
    // built by its own constructor: `constant Complex j = Complex(0,
    // 1)` is the imaginary unit the quasi-static libraries write their
    // impedances with, and the layer that knows records makes the
    // fields of it. Anything else is a name this pass has no
    // environment to read, and leaving it where it was is what
    // happened before.
    let a_record = matches!(&binding, Expr::Call(built, _)
        if lookup(registry, built, &class.name, &class.imports)
            .is_some_and(|of| of.kind == ClassKind::Record));
    // A table written with the matrix brackets - the logic tables of
    // the digital library are `[L, L]` of them - is a list as much as
    // one written with braces, and the difference is only which
    // bracket the author reached for. Reading it as "not a list" is
    // what left `Tables.AndTable` a bare name with an instance path
    // stuck on the front.
    let a_matrix = matches!(binding, Expr::MatrixRows(_)) && super::names::package_tables_open();
    if matches!(binding, Expr::Array(_)) || a_record || a_matrix {
        return Some(binding);
    }
    // A binding that says how to build the array rather than writing
    // it out - `reference_X[nX] = fill(1/nX, nX)` of a medium - is
    // built here. Asked by path the length says nothing: `nX` is
    // declared in the interface and given its value by whoever
    // extends it, which is what the gathering above already knows.
    if !builds_an_array(&binding) {
        return None;
    }
    let known = gathering_settled(registry, class, &constants, depth);
    built_from_the_gathering(&binding, &|named: &str| known.get(named).copied())
}

/// The constants and parameters a package holds, its own and those it
/// inherits. Bases come first, so a class's own declaration overrides
/// an inherited one of the same name.
pub(super) fn gather_package_constants<'a>(
    registry: &HashMap<&str, &'a ClassDef>,
    class: &'a ClassDef,
    depth: usize,
    out: &mut Vec<(String, Option<Expr>)>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        }
        .filter(|found| found.name != class.name);
        if let Some(base) = base {
            gather_package_constants(registry, base, depth + 1, out);
            // What the `extends` says about the base's constants is
            // what this package holds them to be. A medium of the
            // standard library is written `extends PartialMedium(nC =
            // 2)` and declares no `nC` of its own, so the count read
            // through it came from the interface, which says none -
            // and every connector sized by it came out a run of
            // nothing.
            for (name, value) in &extend.modifiers {
                if name.contains('.') {
                    let value = written_whole(registry, class, value);
                    record_overrides::lay_over(registry, base, name, value, out);
                    continue;
                }
                if let Some(held) = out.iter_mut().find(|(existing, _)| existing == name) {
                    held.1 = Some(written_whole(registry, class, value));
                }
            }
        }
    }
    values_from_around(registry, class, depth, out);
    for component in &class.components {
        if matches!(
            component.variability,
            Variability::Constant | Variability::Parameter
        ) {
            let binding = component
                .binding
                .clone()
                .or_else(|| component.start.clone())
                .or_else(|| written_by_modifiers(registry, class, component));
            // Spelled in the terms of the class that wrote it, the way
            // an `extends` modifier already is: `referenceChoice =
            // ReferenceEnthalpy.ZeroAt0K` names an enumeration its own
            // package imported, and settled under a mixture extending
            // that package the head meant nothing and the constant was
            // left a bare name in every body that defaulted to it.
            let binding = match writer_spelling_open() {
                true => binding.map(|value| written_whole(registry, class, &value)),
                false => binding,
            };
            // A declaration of this level outranks what this level's
            // own `extends` said - but only where it says something.
            // `constant SpecificEnthalpy reference_h` in a medium's
            // interface is a declaration with nothing behind it, and
            // overwriting with nothing loses the 104929 the medium
            // gave it through the very `extends` above.
            let held = out
                .iter_mut()
                .find(|(existing, _)| existing == &component.name);
            match (held, binding) {
                (Some(held), Some(value)) => held.1 = Some(value),
                (Some(_), None) => {}
                (None, binding) => out.push((component.name.clone(), binding)),
            }
        }
    }
    // What a package alias wrote on this package, last of all, because
    // it is the outermost thing said about it: `package Medium =
    // MoistAir(extraPropertiesNames = {"CO2"})` names the medium and
    // gives one of its constants a value in the same breath. The alias
    // is a pair of names with nowhere to hold the modifier, so it was
    // set aside under the resolved name when the aliases were
    // gathered - the same store a component-level redeclaration reads.
    // Left unread here, `nC = size(extraPropertiesNames, 1)` counted
    // the interface's empty default and every trace substance vanished.
    //
    // Only at the top of the walk: a base's constants are gathered
    // under the base's own name, and what the alias said belongs to
    // the package the model actually named.
    if depth == 0 {
        if let Some(written) = super::statements::alias_modifiers(&class.name) {
            for (name, value) in written {
                if name.contains('.') {
                    record_overrides::lay_over(registry, class, &name, value, out);
                    continue;
                }
                if let Some(held) = out.iter_mut().find(|(existing, _)| existing == &name) {
                    held.1 = Some(value);
                }
            }
        }
    }
}

/// What a short package gives its constants, read in the class around it.
///
/// `package P2 = P0(k = 2*k)` opens no scope of its own, so the `k` on the
/// right is the one of the class that holds `P2`. Read among the constants
/// of `P2` it was the `k` being given, and doubled at every asking until
/// the depth ran out: 98304 for a `k` of 3. Only a name the package has
/// too is touched, since any other finds its way outwards by itself.
/// `OXIDELICA_SHORT_VALUES_INSIDE=1` keeps the old reading.
fn values_from_around(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
    out: &mut [(String, Option<Expr>)],
) {
    static INSIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *INSIDE.get_or_init(|| std::env::var_os("OXIDELICA_SHORT_VALUES_INSIDE").is_some()) {
        return;
    }
    let given = class.extends.iter().flat_map(|extend| &extend.modifiers);
    if !class.written_short {
        // `extends P0(k = 2*k)` in a body does name the `k` it gives, and
        // that is no value at all.
        for (name, value) in given {
            let mut of_itself = false;
            value.for_each(&mut |inner| of_itself |= matches!(inner, Expr::Ref(n) if n == name));
            if let Some(held) = out.iter_mut().find(|(n, _)| of_itself && n == name) {
                held.1 = None;
            }
        }
        return;
    }
    for (name, value) in given.filter(|(name, _)| !name.contains('.')) {
        let mut around: HashMap<String, Option<Expr>> = HashMap::new();
        value.for_each(&mut |inner| {
            let Expr::Ref(named) = inner else { return };
            let head = named.split('.').next().unwrap_or(named);
            if out.iter().any(|(known, _)| known == head) {
                if let Some(found) = said_around(registry, &class.name, named, head, depth) {
                    around.insert(named.clone(), found);
                }
            }
        });
        if around.is_empty() {
            continue;
        }
        let settled: Option<HashMap<String, Expr>> = around
            .into_iter()
            .map(|(name, value)| value.map(|value| (name, value)))
            .collect();
        if let Some(held) = out.iter_mut().find(|(existing, _)| existing == name) {
            held.1 = settled
                .map(|known| written_whole(registry, class, &substitute_refs(value, &known)));
        }
    }
}

/// The nearest class around a short one that has a constant of the name:
/// its path, or its value in the instance being built where the class is a
/// model. `Some(None)` where the value cannot be told.
fn said_around(
    registry: &HashMap<&str, &ClassDef>,
    inside: &str,
    named: &str,
    head: &str,
    depth: usize,
) -> Option<Option<Expr>> {
    let mut path = inside;
    while let Some((holder, _)) = path.rsplit_once('.') {
        path = holder;
        let Some(class) = registry.get(holder) else {
            continue;
        };
        if let Some(value) =
            super::enclosing_models::constant_of_model(registry, class, head, depth + 1)
        {
            return Some(value.filter(|_| head == named));
        }
        if declared_in(registry, head, holder) {
            return Some(
                (class.kind == ClassKind::Package).then(|| Expr::Ref(format!("{holder}.{named}"))),
            );
        }
    }
    None
}

/// A name an `extends` modifier gives a constant, written out whole
/// under the class that wrote the `extends`.
///
/// `H2O` says `extends SingleGasNasa(data = Common.SingleGasesData.H2O)`
/// and `Common` means something only where `H2O` is written. A medium
/// that extends `H2O` in turn - the standard library's `IdealSteam` -
/// gathers the same modifier and then reads the name from its own
/// package, where `Common` is nobody: the gas data went missing and
/// every enthalpy of steam was refused. The writer is known here and
/// nowhere later, so the name is resolved here. Only a name whose head
/// is a class, alone or as an element of a list - `fluidConstants =
/// {Common.FluidData.H2O}` is the same modifier's neighbour - and
/// anything else is left as it was written.
pub(super) fn written_whole(
    registry: &HashMap<&str, &ClassDef>,
    writer: &ClassDef,
    value: &Expr,
) -> Expr {
    if constant_records_off() {
        return value.clone();
    }
    match value {
        Expr::Array(items) => Expr::Array(
            items
                .iter()
                .map(|item| written_whole(registry, writer, item))
                .collect(),
        ),
        Expr::Ref(named) => {
            let Some((head, tail)) = named.split_once('.') else {
                return value.clone();
            };
            match lookup(registry, head, &writer.name, &writer.imports) {
                Some(found) if found.name != head => Expr::Ref(format!("{}.{tail}", found.name)),
                _ => value.clone(),
            }
        }
        _ => value.clone(),
    }
}

/// A record constant whose value is written on the declaration rather
/// than after an `=`, read back as the constructor call it describes.
///
/// `constant FluidConstants[1] waterConstants(each molarMass = 0.018,
/// ...)` is how the standard library states a medium's fluid data: a
/// record component with `constant` variability and no binding at all,
/// every field set by a modifier of the declaration. The gathering
/// asked only for a binding, found none, and carried the name with no
/// value - so `fluidConstants[1].molarMass` reached the flat model as
/// a name nothing declares. Eighteen media models stood on that.
///
/// The modifiers are turned into the constructor the record would have
/// been written with, so that every road that already reads a record
/// value - the field reader, the array builder - finds what it knows
/// how to read. A field named through a dot (`state.p = ...`) is left
/// alone: it modifies a field's own attribute rather than giving the
/// field a value, and guessing at one is worse than carrying none.
///
/// An array declaration is answered with one element per position, all
/// of them the same call. That is what `each` means, and it is the
/// only form the corpus writes: a record array whose elements differ
/// is given a binding instead, which the caller preferred already.
pub(super) fn written_by_modifiers(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    component: &Component,
) -> Option<Expr> {
    if component.modifiers.is_empty() {
        return None;
    }
    let record = lookup(registry, &component.type_name, &class.name, &class.imports)
        .filter(|of| of.kind == ClassKind::Record)?;
    let fields: Vec<Expr> = component
        .modifiers
        .iter()
        .filter(|(name, _)| !name.contains('.'))
        .map(|(name, value)| Expr::NamedArg(name.clone(), std::sync::Arc::new(value.clone())))
        .collect();
    let further_down = component
        .modifiers
        .iter()
        .filter(|(name, _)| name.contains('.') && !records_inside_unread());
    // One of a record inside, `o(i(x = 3))`, is laid over what the others
    // say; an attribute, `x(min = 0)`, is no part of the value.
    let mut built = (!fields.is_empty()).then(|| Expr::Call(record.name.clone(), fields));
    for (path, value) in further_down {
        let laid =
            record_overrides::with_field(registry, record, built.as_ref(), path, value.clone(), 0);
        built = laid.or(built);
    }
    let built = built?;
    // A scalar is the call itself; an array is that call at each of
    // its positions. A length this pass cannot see is no answer at
    // all - better the name it carried than an array of a guessed size.
    match component.dimensions.as_slice() {
        [] => Some(built),
        [length] => {
            let length = const_eval(length, &HashMap::new())?;
            (length.fract() == 0.0 && (0.0..=MAX_WRITTEN_ELEMENTS).contains(&length))
                .then(|| Expr::Array(vec![built; length as usize]))
        }
        _ => None,
    }
}

/// How long a record array written by modifiers may be before this
/// pass leaves it alone. The declarations that need this are a fluid's
/// constants, which the library writes one or two of; a longer one is
/// a value better carried than copied.
const MAX_WRITTEN_ELEMENTS: f64 = 64.0;

/// A constant's value in the shape its declaration gave it.
///
/// Values travel as numbers; a Boolean written back as `Number(0.0)`
/// is an Integer where a Boolean is needed.
fn as_declared(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    value: f64,
) -> Expr {
    match class_constant_is_boolean(registry, name, scope, imports, depth) {
        true => Expr::Bool(value != 0.0),
        false => Expr::Number(value),
    }
}

/// The same, for a constant found by walking out of the classes this
/// one is written inside: the name is bare, so the walk that found it
/// is the walk that says what it was declared as.
fn enclosing_as_declared(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
    value: f64,
) -> Expr {
    let mut at = scope;
    while let Some((outer, _)) = at.rsplit_once('.') {
        if class_constant_is_boolean(registry, &format!("{outer}.{name}"), outer, &[], depth) {
            return Expr::Bool(value != 0.0);
        }
        at = outer;
    }
    Expr::Number(value)
}

/// Whether a class constant was declared Boolean.
///
/// The value of a constant travels as a number - one and zero - which
/// is what arithmetic wants and what a condition cannot use: `false`
/// arriving as `Number(0.0)` is an Integer where a Boolean is needed,
/// and a medium's `final ph_explicit = true` reached every `if` that
/// asks it as a number. The declaration still says which it was, so
/// the substitution asks before it writes the value down.
/// One element of a constant array, named the way the flat model
/// names one: `Air.data.alow[1]`.
///
/// The scalar road splits a name on its last dot and asks the class
/// for a member of that name, and a subscript sits on the far side of
/// that dot - so `alow[1]` was asked for as a member and nothing
/// answered. Here the subscripts are taken off first, the array asked
/// for whole, and the element read out of what came back.
pub(super) fn constant_element(
    name: &str,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<Expr> {
    let (base, rest) = name.split_once('[')?;
    let subscripts: Vec<usize> = rest
        .strip_suffix(']')?
        .split(',')
        .map(|index| index.trim().parse::<usize>().ok())
        .collect::<Option<Vec<usize>>>()?;
    let mut held = class_constant_array_at(registry, base, scope, imports, 0)
        .or_else(|| record_constant_array_field(registry, base, scope, imports))?;
    for index in subscripts {
        let Expr::Array(items) = held else {
            return None;
        };
        held = items.get(index.checked_sub(1)?)?.clone();
    }
    // A negative number is a negation of one, and reading only the
    // bare literal folded every other coefficient of a NASA gas: the
    // even ones are negative, and they went to the run as names.
    match const_eval(&held, &HashMap::new()) {
        Some(number) => Some(Expr::Number(number)),
        None => matches!(held, Expr::Bool(_) | Expr::Str(_)).then_some(held),
    }
}

/// An array field of a record constant, as the value it was given.
///
/// The twin of [`record_constant_field`] for the fields that are not
/// single numbers: a NASA gas record is seven low coefficients, seven
/// high ones and four constants beside them, and a road that could
/// only read the scalars read a quarter of the record.
fn record_constant_array_field(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
) -> Option<Expr> {
    let (path, field) = name.rsplit_once('.')?;
    let (owner, component) = match path.rsplit_once('.') {
        Some((owner_path, component_name)) => {
            let owner = lookup(registry, owner_path, scope, imports)?;
            let held = declared_record(registry, owner, component_name, false)?;
            (owner, held)
        }
        None => enclosing_record_constant(registry, path, scope)?,
    };
    let written = component
        .modifiers
        .iter()
        .find(|(known, _)| known == field)
        .filter(|_| !record_overrides::written_over(registry, owner, &component.name, 0))
        .map(|(_, value)| value.clone())
        // What the record was given as a whole, rather than field by
        // field: `extends Base(data = Gas(alow = {...}))` is how every
        // ideal gas of the library says which coefficients it has, and
        // that value belongs to the gathering rather than to the
        // declaration, which is the interface's and says nothing.
        .or_else(|| record_binding_array(registry, owner, &component.name, field))
        .or_else(|| {
            let record = lookup(registry, &component.type_name, &owner.name, &owner.imports)?;
            let declared = record
                .components
                .iter()
                .find(|held| held.name == field)?
                .binding
                .as_ref()?;
            Some(default_of_a_constant(
                registry, owner, &component, record, declared,
            ))
        })?;
    let settled = substitute_at(
        &written,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        1,
        true,
    );
    matches!(settled, Expr::Array(_)).then_some(settled)
}

/// Whether a list held by a record constant is left unread in an
/// expression: `OXIDELICA_RECORD_LISTS_UNREAD=1`, the old reading.
fn record_lists_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_LISTS_UNREAD").is_some())
}

/// Whether the field of a list of record constants is read only where
/// each constructor names it, and as one record's where the record
/// declares a value: `OXIDELICA_RECORD_ROWS_UNREAD=1`, the old reading.
fn record_rows_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_ROWS_UNREAD").is_some())
}

/// What a field of a record is worth in a value written by `writer`: a
/// name of another record, or a constructor. One the constructor leaves
/// out is what the record declares for it.
fn field_of_a_value(
    registry: &HashMap<&str, &ClassDef>,
    writer: &ClassDef,
    value: &Expr,
    field: &str,
) -> Option<Expr> {
    let (called, args) = match value {
        Expr::Ref(other) => return Some(Expr::Ref(format!("{other}.{field}"))),
        Expr::Call(called, args) => (called, args),
        _ => return None,
    };
    let record = lookup(registry, called, &writer.name, &writer.imports)
        .filter(|of| of.kind == ClassKind::Record)?;
    let members = super::record_fields::record_components(registry, record, 0);
    // A `final` field is no input of the constructor (12.6).
    let whole = args.len() == members.len();
    let inputs: Vec<&Component> = members.iter().filter(|m| whole || !m.is_final).collect();
    let mut given: HashMap<String, Expr> = HashMap::new();
    for (at, arg) in args.iter().enumerate() {
        match arg {
            Expr::NamedArg(name, value) => given.insert(name.clone(), value.as_ref().clone()),
            by_place => given.insert(inputs.get(at)?.name.clone(), by_place.clone()),
        };
    }
    if let Some(value) = given.get(field) {
        return Some(value.clone());
    }
    let member = members.iter().find(|member| member.name == field)?;
    let declared = member
        .binding
        .clone()
        .or_else(|| written_by_modifiers(registry, record, member))?;
    Some(arrays::in_the_records_terms(
        &declared, record, &members, registry, &given,
    ))
}

/// The list a record constant holds in one of its fields, `A.v.a` or,
/// inside the package `A`, `v.a`.
fn list_of_a_record_constant(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH || record_lists_unread() {
        return None;
    }
    let (path, field) = name.rsplit_once('.')?;
    let (owner, held) = match path.rsplit_once('.') {
        Some((owner, name)) => {
            let owner = lookup(registry, owner, scope, imports)?;
            (owner, declared_record(registry, owner, name, true)?)
        }
        None => {
            // Most names that come here are of components, and which
            // names a class declares is remembered.
            let mut around = Some(scope);
            while !declared_in(registry, path, around?) {
                around = around?.rsplit_once('.').map(|(up, _)| up);
            }
            enclosing_record_constant(registry, path, scope)?
        }
    };
    if !held.dimensions.is_empty() {
        return None;
    }
    let record = lookup(registry, &held.type_name, &owner.name, &owner.imports)
        .filter(|of| of.kind == ClassKind::Record)?;
    let member = super::record_fields::record_components(registry, record, 0)
        .into_iter()
        .find(|member| member.name == field)
        .filter(|member| !member.dimensions.is_empty())?;
    let mut constants = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let value = constants
        .into_iter()
        .find(|(known, _)| *known == held.name)
        .and_then(|(_, value)| value)
        .unwrap_or_else(|| Expr::Call(record.name.clone(), Vec::new()));
    let written = field_of_a_value(registry, owner, &value, field)?;
    let settled = substitute_at(
        &written,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        depth + 1,
        true,
    );
    let list = match settled {
        Expr::Array(_) => settled,
        Expr::MatrixRows(rows) => Expr::Array(rows.into_iter().map(Expr::Array).collect()),
        built if builds_an_array(&built) => built_from_the_gathering(&built, &|_| None)?,
        _ => return None,
    };
    // A value of another length than the field is declared with is no
    // value of it.
    let mut at = &list;
    for dimension in &member.dimensions {
        let Expr::Array(items) = at else { return None };
        if let Some(length) = const_eval(dimension, &HashMap::new()) {
            if length != items.len() as f64 {
                return None;
            }
        }
        at = items.first()?;
    }
    Some(list)
}

/// An array field of a record constant whose value was written as a
/// whole - the array twin of [`record_binding_field`], and the same
/// two readings: a name standing for another record constant, or a
/// constructor with the field among its named arguments.
fn record_binding_array(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    name: &str,
    field: &str,
) -> Option<Expr> {
    let mut constants: Vec<(String, Option<Expr>)> = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let binding = constants
        .iter()
        .find(|(known, _)| known == name)
        .and_then(|(_, held)| held.clone())?;
    if let Expr::Ref(named) = &binding {
        if let Some(held) = class_constant_array_at(
            registry,
            &format!("{named}.{field}"),
            &owner.name,
            &owner.imports,
            1,
        ) {
            return Some(held);
        }
    }
    let settled = substitute_at(
        &binding,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        1,
        true,
    );
    let Expr::Call(_, args) = &settled else {
        return None;
    };
    args.iter().find_map(|arg| match arg {
        Expr::NamedArg(known, value) if known == field => Some(value.as_ref().clone()),
        _ => None,
    })
}

pub(super) fn class_constant_is_boolean(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> bool {
    if depth > MAX_CONSTANT_DEPTH {
        return false;
    }
    let Some((class_path, member)) = name.rsplit_once('.') else {
        return false;
    };
    let Some(class) = lookup(registry, class_path, scope, imports) else {
        return false;
    };
    let mut kinds: Vec<(String, String)> = Vec::new();
    gather_package_constant_types(registry, class, 0, &mut kinds);
    kinds
        .iter()
        .any(|(held, kind)| held == member && kind == "Boolean")
}

/// The declared type of every constant a package holds, its bases
/// included, in the same order [`gather_package_constants`] gathers
/// their values.
fn gather_package_constant_types(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
    out: &mut Vec<(String, String)>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        if let Some(base) = lookup(registry, &extend.base, &class.name, &class.imports) {
            gather_package_constant_types(registry, base, depth + 1, out);
        }
    }
    for component in &class.components {
        if matches!(
            component.variability,
            Variability::Constant | Variability::Parameter
        ) {
            out.retain(|(existing, _)| existing != &component.name);
            out.push((component.name.clone(), component.type_name.clone()));
        }
    }
}

/// Replace every dotted class constant that reduces to a number with
/// that number, and leave everything else exactly as it was.
///
/// The full [`substitute_class_constants`] also folds a dotted constant
/// that comes to an array or a record - it writes the list out where the
/// name stood. A body that is walked rather than inlined carries its own
/// machinery for a record (a field is an element of an array named for
/// the record) and for an array constant, and a list dropped in over the
/// top of that collides with it: the run indexes past the end and panics.
/// So a walked body folds only the scalar constants - a package's
/// `Constants.R_s` - and lets the walk keep the rest. Every reference the
/// arithmetic cannot reduce to a number is returned untouched.
pub(super) fn substitute_scalar_class_constants(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Expr {
    if let Expr::Ref(name) = expr {
        if name.contains('.') {
            if let Some(value) = class_constant_at(registry, name, scope, imports, 0) {
                return if class_constant_is_boolean(registry, name, scope, imports, 0) {
                    Expr::Bool(value != 0.0)
                } else {
                    Expr::Number(value)
                };
            }
        }
    }
    expr.map_children(&mut |child| {
        substitute_scalar_class_constants(child, registry, scope, imports)
    })
}

/// Replace every reference to a class constant with its value.
/// How long a dimension a class declares comes to, where the length is
/// written as a name rather than a digit.
///
/// A random generator declares `output Integer state[nState]` against
/// the `constant Integer nState = 2` of the package it sits in, and a
/// length read as one that cannot be seen is a shape said wrongly
/// everywhere below. The constant belongs to the declaring class's own
/// scope, so it is looked up there and nowhere else: a length taken
/// from a name the class does not own would be a guess.
///
/// `None` where the dimension is not one the compiler can settle, or
/// where what it settles to is not a length.
pub(super) fn declared_length(
    dimension: &Expr,
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
) -> Option<i64> {
    let settled = substitute_class_constants(dimension, registry, &class.name, &class.imports, &[]);
    super::names::const_eval(&settled, &HashMap::new())
        .filter(|length| *length >= 1.0 && length.fract() == 0.0)
        .map(|length| length as i64)
}

/// Whether a record constant brought in by an enclosing class's
/// `import` is read. `OXIDELICA_NO_IMPORTED_RECORDS=1` closes the
/// road, so that one binary answers both ways and the only thing
/// differing between two measurements is this.
fn imported_records_open() -> bool {
    std::env::var_os("OXIDELICA_NO_IMPORTED_RECORDS").is_none()
}

pub(super) fn substitute_class_constants(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
) -> Expr {
    substitute_class_constants_at(expr, registry, scope, imports, shadow, 0)
}

/// See [`substitute_class_constants`]; `depth` counts how many
/// constants deep the question already is.
/// As [`substitute_class_constants`], counting how many constants deep
/// the question already is.
pub(super) fn substitute_deeper(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
    depth: usize,
) -> Expr {
    substitute_at(expr, registry, scope, imports, shadow, depth, true)
}

fn substitute_class_constants_at(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
    depth: usize,
) -> Expr {
    substitute_at(expr, registry, scope, imports, shadow, depth, false)
}

/// Whether the head of the dotted `name` is a component this class
/// declares or inherits while a package outside goes by the same name:
/// the component is the nearer one (5.3.1). A package's own constants
/// are read on the road below, so only another class is asked.
/// `OXIDELICA_PACKAGE_OVER_COMPONENT` keeps the package.
pub(super) fn a_component_hides_the_package(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
) -> bool {
    let Some((head, _)) = name.split_once('.') else {
        return false;
    };
    // What the class declares is held for it, and says no to most names
    // before the registry is walked.
    let head = head.split('[').next().unwrap_or(head);
    let declared = shadow.contains(&head)
        || registry
            .get(scope)
            .is_some_and(|class| class.kind != ClassKind::Package)
            && declared_in(registry, head, scope);
    if !declared && super::enclosing_models::a_variable_stands_before(registry, head, scope) {
        return true;
    }
    declared
        && std::env::var_os("OXIDELICA_PACKAGE_OVER_COMPONENT").is_none()
        && match lookup(registry, head, scope, imports) {
            Some(found) => found.kind == ClassKind::Package,
            // No class goes by it, and what is left outside is a record
            // constant of a package.
            None => !constants_over_components(),
        }
}

/// Whether a record constant of a package outside is read over the
/// component of the same name a class declares:
/// `OXIDELICA_CONSTANT_OVER_COMPONENT=1`, the old reading.
fn constants_over_components() -> bool {
    static OVER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OVER.get_or_init(|| std::env::var_os("OXIDELICA_CONSTANT_OVER_COMPONENT").is_some())
}

/// `I.k` written in a class of a package that declares `replaceable
/// package I`, where the class was asked for through a package that
/// redeclares it: the path of the constant in the one that counts there.
pub(super) fn in_the_package_redeclared(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
) -> Option<String> {
    redeclared_at(registry, name, scope, 0)
}

/// See [`in_the_package_redeclared`]. `depth` counts the second names
/// gone through, which may name one another in a circle.
fn redeclared_at(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    if super::inlining::asked_as_mark().is_empty() || super::inlining::redeclared_whole_unheard() {
        return None;
    }
    // The package named alone, in `package X = S`.
    let (head, rest) = match name.split_once('.') {
        Some((head, rest)) => (head, Some(rest)),
        None => (name, None),
    };
    let mut wrote = scope;
    let declared = loop {
        if let Some(found) = registry.get(format!("{wrote}.{head}").as_str()) {
            break found;
        }
        // `package Q = S` is a second name of `S`, and what `S` is here is
        // asked again.
        if let Some(named) = super::heirs_packages::second_name(registry, wrote, head) {
            let whole = match rest {
                Some(rest) => format!("{named}.{rest}"),
                None => named.to_string(),
            };
            return redeclared_at(registry, &whole, wrote, depth + 1);
        }
        wrote = wrote.rsplit_once('.')?.0;
    };
    if declared.kind != ClassKind::Package
        || !(declared.replaceable || super::heirs_packages::changed_by_an_heir(&declared.name))
    {
        return None;
    }
    let under = super::inlining::asked_as_package(registry, wrote)?;
    let found = lookup(registry, head, &under, &[])?;
    (found.kind == ClassKind::Package && found.name != declared.name).then(|| match rest {
        Some(rest) => format!("{}.{rest}", found.name),
        None => found.name.clone(),
    })
}

/// See [`substitute_class_constants`]. `settle_calls` says whether a
/// call to a library function is to be worked out here as well, which
/// is what a constant's own binding needs - `2*Modelica.Math.asin(1)`
/// is a number, and nothing later would make it one. Ordinary
/// expressions leave their calls standing: inlining them is the job of
/// the pass that knows the shapes involved.
fn substitute_at(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
    depth: usize,
    settle_calls: bool,
) -> Expr {
    let recur = |e: &Expr| substitute_at(e, registry, scope, imports, shadow, depth, settle_calls);
    match expr {
        // `d.k` of a component `d` is that component's, whatever package
        // of that name stands further out.
        Expr::Ref(name)
            if a_component_hides_the_package(registry, name, scope, imports, shadow) =>
        {
            expr.clone()
        }
        Expr::Ref(name) if name.contains('.') => {
            let redeclared = in_the_package_redeclared(registry, name, scope);
            let name = redeclared.as_ref().unwrap_or(name);
            match class_constant_at(registry, name, scope, imports, depth) {
                Some(value) if class_constant_is_boolean(registry, name, scope, imports, depth) => {
                    Expr::Bool(value != 0.0)
                }
                Some(value) => Expr::Number(value),
                None => class_constant_array_at(registry, name, scope, imports, depth)
                    .or_else(|| {
                        // A constant whose value the arithmetic could
                        // not reduce to a number - a medium's
                        // `h_default = specificEnthalpy_pTX(p, T, X)`,
                        // whose body iterates - is left as its binding
                        // with the arguments folded in. The run behind
                        // the value can walk what stands; carried as a
                        // bare name it is refused, which is what eight
                        // fluid models met as `unknown variable
                        // Medium.h_default`. The constant's own path
                        // could not fold it, so the call is handed on
                        // rather than the name.
                        class_constant_binding_at(registry, name, scope, imports, depth)
                    })
                    .or_else(|| field_over_record_array(registry, name, scope, depth))
                    .or_else(|| {
                        field_over_record_array_by_path(registry, name, scope, imports, depth)
                    })
                    .or_else(|| list_of_a_record_constant(registry, name, scope, imports, depth))
                    .unwrap_or_else(|| expr.clone()),
            }
        }
        Expr::Ref(name) => {
            // What is written nearest is what a name means: a loop's
            // variable first, then what the class itself declares or
            // inherits, then its imports, then the packages it is
            // written inside. A class that is itself a package holds
            // the constant being asked for, so there a declaration
            // outranks the imports and not the walk outwards.
            //
            // Asked before anything outside is: most names are the
            // class's own, and for those no walk outwards is made.
            let shadowed = shadow.contains(&name.as_str());
            let declared = !shadowed && nearer_names_open() && declared_in(registry, name, scope);
            let hidden = shadowed
                || (declared
                    && registry
                        .get(scope)
                        .is_some_and(|class| class.kind != ClassKind::Package));
            let outranked = declared || (shadowed && nearer_names_open());
            // A constant brought in by name is written without one:
            // `import Modelica.Constants.pi;` and then `pi`.
            if let Some(target) = imports
                .iter()
                .filter(|_| !outranked)
                .find(|(local, _)| local == name)
                .map(|(_, target)| target)
            {
                if let Some(value) = class_constant_at(registry, target, scope, imports, depth) {
                    return as_declared(registry, target, scope, imports, depth, value);
                }
                if let Some(value) =
                    class_constant_array_at(registry, target, scope, imports, depth)
                {
                    return value;
                }
            }
            // A package opened wholesale (`import A.*;`) also brings its
            // constants in, but at the bottom of the pile: a component
            // of the model with the same name outranks it, so only a
            // name that is not one is looked for among them.
            if !shadowed && !declared {
                for (_, target) in imports.iter().filter(|(local, _)| local == WILDCARD_IMPORT) {
                    if let Some(value) = class_constant_at(
                        registry,
                        &format!("{target}.{name}"),
                        scope,
                        imports,
                        depth,
                    ) {
                        return as_declared(
                            registry,
                            &format!("{target}.{name}"),
                            scope,
                            imports,
                            depth,
                            value,
                        );
                    }
                }
            }
            // A constant of a package this class is written inside is
            // named without one: `nXi` inside `BaseProperties` is the
            // medium's. Only packages are asked - what a model holds is
            // not in view of what is written inside another class of it.
            if !hidden {
                if let Some(value) = enclosing_constant(registry, name, scope, depth) {
                    // Only at the top of the equation's own
                    // substitution. Below it a constant is being
                    // settled to a number - `data.R_s` of an ideal gas
                    // is `R_NASA_2002/MM`, worked out through here -
                    // and a name there is a number lost.
                    if depth == 0 && !settle_calls {
                        if let Some(minted) = mint_enclosing_constant(registry, name, scope, value)
                        {
                            return minted;
                        }
                    }
                    return enclosing_as_declared(registry, name, scope, depth, value);
                }
                // What a package this class is written inside brought
                // in by name is in view here too: the flux tubes say
                // `import Modelica.Constants.mu_0` once at the top of
                // the library and every shape below writes `mu_0`.
                if let Some(value) = enclosing_import(registry, name, scope, depth) {
                    return Expr::Number(value);
                }
                // The same import, where what it brought in is a
                // record rather than a number: `import
                // Modelica.ComplexMath.j` at the top of a block, and
                // `j` written in a function body inside it.
                // `OXIDELICA_NO_IMPORTED_RECORDS=1` closes this road,
                // so that one binary can be measured both ways.
                if imported_records_open() {
                    if let Some(value) =
                        super::lookup::enclosing_import_array(registry, name, scope, depth)
                    {
                        return value;
                    }
                }
                // The same walk for a constant that comes to a list
                // rather than a number: `NotTable` of a logic package
                // is a constant array, named inside the package as it
                // stands. Left unanswered the name travels into the
                // flat model with the instance path on the front,
                // which nothing declares.
                if let Some(value) = enclosing_constant_array(registry, name, scope, depth) {
                    return value;
                }
                // A record constant of a package this class is written
                // inside, named bare: `-j*log(...)` in the body of
                // `ComplexMath.asin`, where `j` is `constant Complex j =
                // Complex(0, 1)` of `ComplexMath` itself. The import
                // road above reads the same constant when it was
                // brought in by name; written beside it, it was asked
                // only as a number or a list, neither answered, and
                // the bare name travelled into the flat model.
                if let Some(value) = enclosing_record_constant_whole(registry, name, scope, depth) {
                    return value;
                }
                // The same array, asked of the medium the body was
                // called under rather than the interface it is written
                // in. By scope, `X_default` inside `PartialMedium` is
                // `fill(1/nX, nX)` with no `nX` behind it; the medium
                // the model named holds both the `nX` and the
                // `reference_X` that give it a length. The array twin
                // of `mint_asked_as_constant` below, which does the
                // same for a scalar.
                if let Some(value) = asked_as_constant_array(registry, name, scope, depth) {
                    return value;
                }
                // Nothing above answered, and this road does not fold
                // - so a medium's constant becomes a name of the flat
                // model rather than the digit a parameter's road would
                // take. The name keeps the unit the declaration gave
                // it, which is the whole reason not to fold.
                if let Some(minted) = mint_asked_as_constant(registry, name, scope, depth) {
                    return minted;
                }
            }
            expr.clone()
        }
        Expr::Number(_) | Expr::Bool(_) | Expr::Str(_) | Expr::Time => expr.clone(),
        // A library gives the language's own operators a place in its
        // tree with `external "builtin" y = asin(u)`; a call to one of
        // those is a call to the operator.
        // `size(substanceNames, 1)` where the list is a constant of the
        // package: this is what a medium counts its substances with,
        // and the length is in the declaration rather than anywhere a
        // later pass would look.
        Expr::Call(name, args)
            if settle_calls
                && name == "size"
                && matches!(args.first(), Some(Expr::Ref(_)))
                && depth <= MAX_CONSTANT_DEPTH =>
        {
            let Some(Expr::Ref(named)) = args.first() else {
                unreachable!("just matched a name")
            };
            match enclosing_binding(registry, named, scope) {
                Some(Expr::Array(items)) => Expr::Number(items.len() as f64),
                // A table written with the matrix brackets, counted by
                // the dimension asked: `hasDensity = not
                // (size(tableDensity, 1) == 0)` is how a table-based
                // medium says it was given one.
                Some(Expr::MatrixRows(rows)) if !chosen_arrays_off() => match args.get(1) {
                    Some(Expr::Number(one)) if *one == 1.0 => Expr::Number(rows.len() as f64),
                    Some(Expr::Number(two)) if *two == 2.0 && !rows.is_empty() => {
                        Expr::Number(rows[0].len() as f64)
                    }
                    _ => expr.clone(),
                },
                _ => expr.clone(),
            }
        }
        // A function handed over in a model is known by its whole name from
        // here on, written with the dot in front: the instance path goes in
        // front of what is left short. One reached by another name than its
        // own is left, since a short package on the way may give its
        // constants other values, and the whole name forgets them.
        Expr::Call(name, args)
            if name == crate::ast::PARTIAL_CALL && !super::arrays::bare_functions_refused() =>
        {
            let in_a_body = registry
                .get(scope)
                .is_some_and(|class| class.kind == ClassKind::Function);
            let mut args = args.iter();
            let mut brought = Vec::new();
            let target = args.next().map(|target| match target {
                Expr::Ref(named) if !in_a_body => lookup(registry, named, scope, imports)
                    .filter(|found| {
                        found.kind == ClassKind::Function
                            && (found.name == *named
                                || found.name.ends_with(&format!(".{named}"))
                                || super::arrays::plainly_replaced(found, named, imports)
                                || super::arrays::replaced_with_values(found, named, imports)
                                    .map(|values| brought = values)
                                    .is_some())
                    })
                    // `import T.L1.v`, where `L1` only inherits `v`, is asked
                    // under `L1` where the copy is made.
                    .filter(|found| {
                        super::arrays::receivers_forget()
                            || super::inlining::reached_through(
                                named, found, registry, scope, imports,
                            )
                            .is_none()
                    })
                    .map_or_else(
                        || target.clone(),
                        |found| {
                            let name = super::arrays::handed_from_here(found, registry);
                            Expr::Ref(format!(".{name}"))
                        },
                    ),
                _ => target.clone(),
            });
            let written: Vec<Expr> = args.map(recur).collect();
            let given = |input: &str| {
                let named = |arg: &Expr| matches!(arg, Expr::NamedArg(name, _) if name == input);
                written.iter().any(named)
            };
            // What the hand-over itself fills in outranks them.
            brought.retain(|(input, _)| !given(input));
            let brought = brought
                .into_iter()
                .map(|(input, value)| Expr::NamedArg(input, std::sync::Arc::new(value)));
            let rest: Vec<Expr> = brought.chain(written).collect();
            Expr::Call(name.clone(), target.into_iter().chain(rest).collect())
        }
        Expr::Call(name, args) => {
            if let Some(handed) =
                super::arrays::named_functions_handed(name, args, registry, scope, imports, shadow)
            {
                return recur(&Expr::Call(name.clone(), handed));
            }
            let args: Vec<Expr> = args.iter().map(recur).collect();
            // `S.f` in a class of a package whose `S` was replaced.
            let replaced = super::components::class_asked_under(registry, name, scope);
            let name = replaced.as_ref().unwrap_or(name);
            let found = lookup(registry, name, scope, imports)
                .or_else(|| through_base_imports(registry, name, scope, settle_calls));
            if let Some(builtin) = found.and_then(|class| class.builtin.clone()) {
                return Expr::Call(builtin, args);
            }
            match found.filter(|_| settle_calls && depth <= MAX_CONSTANT_DEPTH) {
                Some(class) if class.kind == ClassKind::Function => {
                    // A column of a table written with the matrix
                    // brackets is handed over as the list it is:
                    // `fitting(tableDensity[:, 1], ...)` is how every
                    // table-based medium fits its coefficients, and a
                    // colon handed into a body means nothing there.
                    let args: Vec<Expr> = match chosen_arrays_off() {
                        true => args,
                        false => args
                            .into_iter()
                            .map(|arg| match &arg {
                                Expr::Index(..) | Expr::Elementwise(..) | Expr::If(..) => {
                                    as_list(&arg).unwrap_or(arg)
                                }
                                _ => arg,
                            })
                            .collect(),
                    };
                    // A record handed to the body is handed as its
                    // fields, the way the model's own road hands one:
                    // `density(state)` of a linear fluid, where `state`
                    // is a sibling constant built by `setState_pT`, or
                    // a constructor written out in place. Left as it
                    // was, the body read `s.d` off a name that holds
                    // nothing, and the parameter the medium's constants
                    // feed was refused for a variable no model writes.
                    let args: Vec<Expr> = match constant_records_off() {
                        true => args,
                        false => args
                            .into_iter()
                            .map(|arg| {
                                record_as_fields(&arg, registry, scope, imports, depth)
                                    .unwrap_or(arg)
                            })
                            .collect(),
                    };
                    let shapes: Vec<Vec<i64>> = args.iter().map(|_| Vec::new()).collect();
                    // The function the call really means: the medium this
                    // was asked under may have redeclared it with inputs
                    // its base never had.
                    // A constant binds `outer(a)` where `outer` is
                    // written in a base and calls a `replaceable`
                    // sibling the model's package redeclared. The call
                    // is bare - no head names the package - so nothing
                    // here says under which class the body's own names
                    // are read. The scope this was asked from is that
                    // package, held across the body so the redeclared
                    // sibling is found where the base only declared it
                    // partial.
                    let _asked = class
                        .name
                        .rsplit_once('.')
                        .filter(|(pkg, _)| {
                            scope != *pkg && inlining::descends_from(registry, scope, pkg)
                        })
                        .and_then(|_| inlining::AskedAs::under(scope));
                    // A call written through a package the function is
                    // inherited into - `StandardWater.setState_pT`,
                    // whose body the two-phase interface wrote - is
                    // asked under that package, the way the model's
                    // road asks `Medium.density`. By the class that
                    // wrote it, the body's `setState_pTX` is the
                    // interface's partial one, which assigns nothing,
                    // and the linear fluid's reference state was
                    // refused for a phase no body gave it.
                    let _written = match constant_records_off() {
                        true => None,
                        false => name.rsplit_once('.').and_then(|(head, _)| {
                            let package = lookup(registry, head, scope, imports)?;
                            if inlining::path_through(head, package, registry, scope, imports)
                                .is_some()
                            {
                                return inlining::AskedAs::through(
                                    head, package, registry, scope, imports,
                                );
                            }
                            (package.kind == ClassKind::Package
                                && !class.name.starts_with(&format!("{}.", package.name)))
                            .then(|| inlining::AskedAs::under(&package.name))?
                        }),
                    };
                    // And a call with no name of its own for the package
                    // it was written in, to a function that package only
                    // inherits: see `AskedAs::inherited_into`.
                    // A name brought in by an `import` or a short class
                    // may lead through a package of its own.
                    let _named =
                        inlining::AskedAs::by_another_name(name, class, registry, scope, imports);
                    let _inherited = inlining::AskedAs::inherited_into(class, scope, registry);
                    let class = inlining::function_asked_under(class, registry);
                    inlining::inline_function(
                        class,
                        &args,
                        &shapes,
                        &HashMap::new(),
                        registry,
                        depth,
                    )
                    .unwrap_or_else(|_| Expr::Call(name.clone(), args))
                }
                _ => Expr::Call(name.clone(), args),
            }
        }
        // The variable of a reduction is the nearest name its body can
        // say, and is not in view of the range it walks: the `j` of
        // `sum(j for j in 1:3)` is no constant `j` standing outside.
        Expr::Comprehension(body, variable, range) if nearer_names_open() => {
            let mut inside = shadow.to_vec();
            inside.push(variable);
            let body = substitute_at(body, registry, scope, imports, &inside, depth, settle_calls);
            Expr::Comprehension(
                std::sync::Arc::new(body),
                variable.clone(),
                std::sync::Arc::new(recur(range)),
            )
        }
        // The same field over the whole array, written with the slice
        // spelled out: `fluidConstants[:].molarMass` of a mixture.
        Expr::Member(base, field)
            if matches!(base.as_ref(), Expr::Index(of, subscripts)
                if matches!(of.as_ref(), Expr::Ref(head) if !head.contains('.'))
                    && matches!(subscripts.as_slice(), [Expr::ColonSubscript])) =>
        {
            let Expr::Index(of, _) = base.as_ref() else {
                unreachable!("matched above")
            };
            let Expr::Ref(head) = of.as_ref() else {
                unreachable!("matched above")
            };
            field_over_record_array(registry, &format!("{head}.{field}"), scope, depth)
                .unwrap_or_else(|| expr.map_children(&mut |child| recur(child)))
        }
        _ => expr.map_children(&mut |child| recur(child)),
    }
}

/// Whether a name means what is written nearest before it means an
/// import or a constant of a package outside. `OXIDELICA_NO_NEARER_NAMES`
/// reads the outer constant over the nearer name, as before, so that
/// one binary gives both numbers. Asked of every bare name there is, so
/// the environment is read once.
pub(super) fn nearer_names_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| std::env::var_os("OXIDELICA_NO_NEARER_NAMES").is_none())
}

/// The bound names an expression says, to be held back from the
/// constants outside: a loop's variable is declared by no class, and
/// the bindings of a section are the one place that knows it. Only the
/// names the expression says are gathered, since a long section binds
/// thousands and an expression says a few; and what the class declares
/// is left out, since the substitution knows it by itself.
pub(super) fn bound_names<'a>(
    expr: &'a Expr,
    bindings: &HashMap<String, Expr>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    if nearer_names_open() {
        expr.for_each(&mut |inner| {
            if let Expr::Ref(name) = inner {
                if bindings.contains_key(name)
                    && !names.contains(&name.as_str())
                    && !declared_in(registry, name, scope)
                {
                    names.push(name);
                }
            }
        });
    }
    names
}

/// The bare names an expression says that belong to the model being
/// flattened, to be held back where the expression is already written
/// in the flat model's names.
///
/// A modifier `c(p = 2*k)` is worked out inside the class of `c`, and
/// an argument `f(k)` comes back out of the body of `f`; by then the
/// `k` is a component of the model at the top, whose names carry no
/// path in front. Read in the class or the body it was handed to, it
/// was taken for a constant `k` of the package that one is written in.
pub(super) fn names_of_the_top<'a>(
    expr: &'a Expr,
    registry: &HashMap<&str, &ClassDef>,
) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    if nearer_names_open() {
        TOP.with(|top| {
            let top = top.borrow();
            expr.for_each(&mut |inner| {
                if let Expr::Ref(name) = inner {
                    // A dotted name is held back by its head, the
                    // component the path starts from.
                    let head = name.split(['.', '[']).next().unwrap_or(name);
                    if !names.contains(&head) && declared_in(registry, head, &top) {
                        names.push(head);
                    }
                }
            });
        });
    }
    names
}

thread_local! {
    /// The class being flattened into a model of its own.
    pub(super) static TOP: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

thread_local! {
    /// The names each class declares or inherits, by the class, for as
    /// long as one registry stands.
    pub(super) static DECLARED: std::cell::RefCell<
        HashMap<String, std::collections::HashSet<String>>,
    > = std::cell::RefCell::new(HashMap::new());
}

/// Whether the class a name was written in declares it, or inherits it.
pub(super) fn declared_in(registry: &HashMap<&str, &ClassDef>, name: &str, scope: &str) -> bool {
    if let Some(known) = DECLARED.with(|held| {
        held.borrow()
            .get(scope)
            .map(|declared| declared.contains(name))
    }) {
        return known;
    }
    let mut declared = std::collections::HashSet::new();
    if let Some(class) = registry.get(scope) {
        gather_declared_names(registry, class, 0, &mut declared);
    }
    let known = declared.contains(name);
    if super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        DECLARED.with(|held| held.borrow_mut().insert(scope.to_string(), declared));
    }
    known
}

fn gather_declared_names(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
    out: &mut std::collections::HashSet<String>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => super::inheritance::inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        };
        if let Some(base) = base {
            gather_declared_names(registry, base, depth + 1, out);
        }
    }
    out.extend(class.components.iter().map(|held| held.name.clone()));
}

/// What a constant of an enclosing package was declared to be, before
/// anything is made of it.
///
/// `constant Integer nS = size(substanceNames, 1)` asks how long a
/// list of names is, and the list is a constant of the same package or
/// of one it is written inside. Nothing later knows the name, so the
/// length is read here.
fn enclosing_binding(registry: &HashMap<&str, &ClassDef>, name: &str, scope: &str) -> Option<Expr> {
    let mut prefix = scope;
    loop {
        if let Some(owner) = registry
            .get(prefix)
            .filter(|owner| owner.kind == ClassKind::Package)
        {
            let mut constants = Vec::new();
            gather_package_constants(registry, owner, 0, &mut constants);
            if let Some((_, binding)) = constants.iter().find(|(known, _)| known == name) {
                return binding.clone();
            }
        }
        let (head, _) = prefix.rsplit_once('.')?;
        prefix = head;
    }
}

/// A constant of an enclosing package that comes to a list rather
/// than a number.
///
/// [`enclosing_constant`] answers a name that is a number; a name that
/// is a vector - a logic package's `NotTable`, a colour of three - has
/// no answer there, and left alone it travels into the flat model with
/// the instance path on the front, which nothing declares. The binding
/// is read in the package that holds it, since what it is written in
/// terms of is that package's own.
fn enclosing_constant_array(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let mut prefix = scope;
    loop {
        if let Some(answer) = registry
            .get(prefix)
            .filter(|_| prefix != scope)
            .and_then(|of| super::enclosing_models::constant_of_model(registry, of, name, depth))
        {
            return answer.filter(|value| matches!(value, Expr::Array(_)));
        }
        if let Some(owner) = registry
            .get(prefix)
            .filter(|owner| owner.kind == ClassKind::Package)
        {
            // The medium on the mark before the interface, as the
            // scalar road already does it: `extends Base(reference_X =
            // {0.768, 0.232})` in the medium and `fill(1/nX, nX)` in the
            // interface are one name, and a model written inside the
            // interface - `BaseProperties` - read the interface's list
            // with the medium's length, which was `{1, 1}` without a
            // word where the combustion air said otherwise.
            if !interface_array_kept() {
                if let Some(under) = super::inlining::asked_as_package(registry, &owner.name) {
                    if let Some(medium) = registry.get(under.as_str()) {
                        if let Some(answer) =
                            constant_array_of_package(registry, medium, name, depth + 1)
                        {
                            return Some(answer);
                        }
                    }
                }
            }
            if let Some(answer) = constant_array_of_package(registry, owner, name, depth) {
                return Some(answer);
            }
        }
        let (head, _) = prefix.rsplit_once('.')?;
        prefix = head;
    }
}

/// A record constant declared by a package the scope is written inside,
/// named bare, as the record it comes to.
///
/// The cheap question first, and the only one most names reach: does a
/// package on the way out declare a constant of this name itself, of a
/// type that is a record. Only then is the dotted road asked for the
/// value, by the whole path the import road would have used. Inherited
/// declarations are not walked: the gathering of a package is the dear
/// part of the constants layer, and the case this is for - `j` beside
/// the functions of `ComplexMath` - is declared where it is read.
fn enclosing_record_constant_whole(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH
        || std::env::var_os("OXIDELICA_NO_BARE_RECORD_CONSTANTS").is_some()
    {
        return None;
    }
    let mut prefix = scope;
    loop {
        if prefix != scope
            && registry.get(prefix).is_some_and(|of| {
                super::enclosing_models::declares(registry, of, name)
                    || super::enclosing_models::hides(registry, of, name)
            })
        {
            return None;
        }
        if let Some(owner) = registry
            .get(prefix)
            .filter(|owner| owner.kind == ClassKind::Package)
        {
            if let Some(held) = owner
                .components
                .iter()
                .find(|c| c.name == name && c.variability == Variability::Constant)
            {
                if !held.dimensions.is_empty() {
                    return None;
                }
                let record = lookup(registry, &held.type_name, &owner.name, &owner.imports)
                    .filter(|of| of.kind == ClassKind::Record)?;
                // Only an operator record of single numbers - the
                // record the language means to be worked on whole, as
                // `-j*log(...)` works on `j`. A record holding an
                // array, or one handed to a call as data, has roads of
                // its own: laid out as a list here, a gas's data shifted
                // the arguments of a function handed over, and an array
                // field reached a walked body in an arithmetic
                // expression.
                if record.components.iter().any(|c| !c.dimensions.is_empty())
                    || !record.extends.is_empty()
                    || !super::operators::declares_operators(registry, &record.name)
                {
                    return None;
                }
                let path = format!("{}.{name}", owner.name);
                return class_constant_array_at(
                    registry,
                    &path,
                    &owner.name,
                    &owner.imports,
                    depth + 1,
                );
            }
        }
        let (head, _) = prefix.rsplit_once('.')?;
        prefix = head;
    }
}

/// What one package makes of a constant array named plainly in it.
///
/// The body of the scope walk above, lifted so the asked-as road can
/// ask the same of the medium a body was called under: by scope the
/// interface a media function is written in says `reference_X =
/// fill(1/nX, nX)` with no `nX` behind it, and the medium the model
/// named is the one place the number stands.
fn constant_array_of_package(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    name: &str,
    depth: usize,
) -> Option<Expr> {
    let mut constants = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let (_, binding) = constants.iter().find(|(known, _)| known == name)?;
    let binding = binding.clone()?;
    // A constant written on another of the same package -
    // `X_default = reference_X` - is that other one, the
    // way the dotted road already reads it
    // (`class_constant_array_at`, one hop within the
    // gathered basket). The basket is in hand from the
    // gather just above, so the hop is a read, not a walk,
    // and the gate below judges whatever it finds. One hop,
    // not a loop: the corpus writes exactly one, and a
    // chain of two stays refused until a model shows one.
    //
    // The hop may land outside the basket. A medium is written
    // `extends PartialTwoPhaseMedium(fluidConstants = waterConstants)`
    // and `waterConstants` is a constant of `Modelica.Media.Water`, the
    // package the medium is written inside rather than one it extends -
    // so the gathering, which walks bases and not parents, does not
    // hold it. Read only when the basket has no answer, and only for a
    // bare name, so the dear walk is not paid for by the bindings that
    // settle here.
    let binding = match &binding {
        Expr::Ref(other) => constants
            .iter()
            .find(|(known, _)| known == other)
            .and_then(|(_, held)| held.clone())
            .or_else(|| enclosing_constant_array(registry, other, &owner.name, depth + 1))
            .unwrap_or(binding),
        _ => binding,
    };
    // The cheap judgment first. Substituting a binding
    // walks it whole and inlines every call in it, and
    // this is asked of every name written anywhere: a
    // binding that is neither a list nor a way of
    // building one can answer nothing here, and asking
    // it costs a body written out per asking. That order
    // was four hundred thousand inlinings over one model.
    // A table written with the matrix brackets is a list as much as one
    // written with braces - the dotted road already reads it so - and
    // every table-based medium writes its tables that way.
    let a_matrix = |binding: &Expr| {
        matches!(binding, Expr::MatrixRows(_))
            && super::names::package_tables_open()
            && !chosen_arrays_off()
    };
    if !matches!(binding, Expr::Array(_))
        && !a_matrix(&binding)
        && !builds_an_array(&binding)
        && !chooses_an_array(&binding)
        && !reads_a_field_across(&binding)
    {
        return None;
    }
    let binding = substitute_at(
        &binding,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        depth + 1,
        true,
    );
    // A binding that picks between arrays is the side its condition
    // picks, once the condition has come to a number. Unsettled, it is
    // no list and answers nothing here.
    let binding = match binding {
        Expr::If(condition, then, other)
            if chooses_an_array(&Expr::If(condition.clone(), then.clone(), other.clone())) =>
        {
            match const_eval(&condition, &HashMap::new()) {
                Some(truth) if truth != 0.0 => {
                    as_list(&then).unwrap_or_else(|| std::sync::Arc::unwrap_or_clone(then))
                }
                Some(_) => {
                    as_list(&other).unwrap_or_else(|| std::sync::Arc::unwrap_or_clone(other))
                }
                None => return None,
            }
        }
        binding => binding,
    };
    if matches!(binding, Expr::Array(_)) || a_matrix(&binding) {
        return Some(binding);
    }
    // A binding that says how to build the array rather
    // than writing it out - `fill(1/nX, nX)` - is built
    // here, against what the owner's own gathering settled.
    // The substitution above cannot reach that: it asks by
    // scope, and by scope the interface says nothing.
    //
    // The gathering is worked out only for such a binding.
    // Asked of every name that is not an array - which is
    // nearly every name - it is a fixpoint over a whole
    // package per asking, and the library felt it at once.
    if !builds_an_array(&binding) {
        return None;
    }
    built_from_the_gathering(&binding, &|named: &str| {
        enclosing_constant(registry, named, &owner.name, depth + 1)
    })
}

/// What a package's constants come to, worked out against each other.
///
/// One may be written on another - `nXi = if reducedX then nS - 1 else
/// nS` - and reading them by path would ask the interface, which for a
/// medium's own numbers says nothing. Each round settles what it can;
/// one built on another settles a round later, so the rounds run until
/// nothing new comes of them.
fn gathering_settled(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    constants: &[(String, Option<Expr>)],
    depth: usize,
) -> HashMap<String, f64> {
    let mut known: HashMap<String, f64> = HashMap::new();
    loop {
        let before = known.len();
        for (other, value) in constants {
            if known.contains_key(other) {
                continue;
            }
            let Some(value) = value else { continue };
            let settled = substitute_at(
                value,
                registry,
                &owner.name,
                &owner.imports,
                &[],
                depth + 1,
                true,
            );
            let number = const_eval(&settled, &known)
                .or_else(|| const_eval(&elements_read(&settled, constants, &known)?, &known));
            if let Some(number) = number {
                known.insert(other.clone(), number);
            }
        }
        if known.len() == before {
            break;
        }
    }
    known
}

/// An array a constant is written as rather than written out.
///
/// `constant MassFraction reference_X[nX] = fill(1/nX, nX)` is how a
/// medium says every substance has an equal share, and the length is
/// another constant of the same package. Measured, such a binding has
/// always answered; built, never - so a model equating against it
/// stood on a name nothing declares.
///
/// Only the three the language builds outright, and only where the
/// gathering settles their arguments. A widening: what answered before
/// answers the same, and what answered nothing may now answer an
/// array.
/// Whether a binding reads one field across a constant array of
/// records: `MMX = data[:].MM`, or `data.MM` without the slice. That is
/// a list as much as one written out, and the substitution below reads
/// it through [`field_over_record_array`] - but the cheap gate in front
/// of it asked only for lists and the ways of building one, so an
/// ideal-gas mixture's `MMX`, named plainly inside its own functions,
/// was turned away and reached the run as `MMX[1]`, which nothing
/// declares. The same constant named by its path was always read.
/// `OXIDELICA_NO_FIELD_ARRAY_CONSTANTS=1` turns it away as before.
fn reads_a_field_across(binding: &Expr) -> bool {
    if std::env::var_os("OXIDELICA_NO_FIELD_ARRAY_CONSTANTS").is_some() {
        return false;
    }
    match binding {
        Expr::Member(base, _) => matches!(base.as_ref(), Expr::Index(of, subscripts)
            if matches!(of.as_ref(), Expr::Ref(head) if !head.contains('.'))
                && matches!(subscripts.as_slice(), [Expr::ColonSubscript])),
        Expr::Ref(name) => name
            .split_once('.')
            .is_some_and(|(head, field)| !field.contains('.') && !head.contains('[')),
        _ => false,
    }
}

/// Whether a binding says how to build an array rather than what is
/// in one. Asked before the owner's gathering is worked out, which is
/// dear.
fn builds_an_array(binding: &Expr) -> bool {
    let constructor = |expr: &Expr| {
        matches!(expr, Expr::Call(name, args)
            if matches!(name.as_str(), "fill" | "zeros" | "ones") && !args.is_empty())
    };
    constructor(binding)
        || scaled_constructor(binding).is_some_and(|(_, _, built)| constructor(built))
}

/// A constructor scaled by a number: `C_nominal[nC] = 1.0e-6*ones(nC)`
/// is how every medium states the nominal size of its trace
/// substances, and the product is as much a way of building an array
/// as the constructor under it. Handed back as the operator, the
/// factor and the side that builds, so the builder can build the one
/// and scale it by the other.
///
/// Only a product on either side and a quotient with the constructor
/// on the left, which are the element-by-element readings the language
/// gives an array and a scalar; a scalar divided by an array is not
/// one of them.
fn scaled_constructor(binding: &Expr) -> Option<(BinOp, &Expr, &Expr)> {
    if scaled_arrays_off() {
        return None;
    }
    let is_constructor = |expr: &Expr| {
        matches!(expr, Expr::Call(name, _)
        if matches!(name.as_str(), "fill" | "zeros" | "ones"))
    };
    match binding {
        Expr::Bin(op @ (BinOp::Mul | BinOp::Div), left, right) if is_constructor(left) => {
            Some((*op, right.as_ref(), left.as_ref()))
        }
        Expr::Bin(BinOp::Mul, left, right) if is_constructor(right) => {
            Some((BinOp::Mul, left.as_ref(), right.as_ref()))
        }
        _ => None,
    }
}

/// Whether a constant's binding hands its records to a body as they
/// were written, as it did before: the switch that lets one binary give
/// both numbers.
fn constant_records_off() -> bool {
    std::env::var_os("OXIDELICA_CONSTANT_RECORDS_OFF").is_some()
}

/// A record handed to a function inside a constant's binding, as the
/// list of its fields in the order the record declares them - which is
/// the shape the body's binder takes a record in.
///
/// Two spellings reach here. A constructor written in place, `S(h = 1,
/// d = 3)`, is read field by field, a field it leaves out taking its
/// declaration's value. A name, `state`, is a record constant of a
/// package in view - a linear fluid's reference state, `setState_pT(
/// reference_p, reference_T)` - and its binding is worked out under the
/// package that holds it. Anything else is not a record this can read,
/// and `None` leaves the argument as it was.
fn record_as_fields(
    arg: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    match arg {
        Expr::Call(called, given) => {
            let record = lookup(registry, called, scope, imports)
                .filter(|of| of.kind == ClassKind::Record)?;
            let declared = super::record_fields::record_components(registry, record, 0);
            let mut position = 0;
            let mut fields = Vec::new();
            for field in record_fields_of(registry, record, 0) {
                let named = given.iter().find_map(|arg| match arg {
                    Expr::NamedArg(name, value) if *name == field => Some((**value).clone()),
                    _ => None,
                });
                let value = named.or_else(|| {
                    let taken = given
                        .get(position)
                        .filter(|arg| !matches!(arg, Expr::NamedArg(..)))
                        .cloned();
                    position += usize::from(taken.is_some());
                    taken
                });
                let value = match value {
                    Some(value) => value,
                    None => substitute_at(
                        declared
                            .iter()
                            .find(|c| c.name == field)?
                            .binding
                            .as_ref()?,
                        registry,
                        &record.name,
                        &record.imports,
                        &[],
                        depth + 1,
                        true,
                    ),
                };
                fields.push(value);
            }
            Some(Expr::Array(fields))
        }
        Expr::Ref(named) => {
            let (owner, held) = match named.rsplit_once('.') {
                None => enclosing_record_constant(registry, named, scope)?,
                Some((head, member)) => {
                    let owner = lookup(registry, head, scope, imports)?;
                    (owner, declared_record(registry, owner, member, true)?)
                }
            };
            // Only a record: a constant array handed by name is a list
            // already, and the binder reads it as one.
            lookup(registry, &held.type_name, &owner.name, &owner.imports)
                .filter(|of| of.kind == ClassKind::Record)?;
            let mut constants = Vec::new();
            gather_package_constants(registry, owner, 0, &mut constants);
            let binding = constants
                .iter()
                .find(|(known, _)| *known == held.name)
                .and_then(|(_, binding)| binding.clone())?;
            let settled = substitute_at(
                &binding,
                registry,
                &owner.name,
                &owner.imports,
                &[],
                depth + 1,
                true,
            );
            match settled {
                Expr::Array(_) => Some(settled),
                other => record_as_fields(&other, registry, &owner.name, &owner.imports, depth + 1),
            }
        }
        _ => None,
    }
}

/// Whether a constructor scaled by a number is left unread, as it was
/// before: the switch that lets one binary give both numbers.
fn scaled_arrays_off() -> bool {
    std::env::var_os("OXIDELICA_SCALED_ARRAYS_OFF").is_some()
}

/// Whether a binding picks between two arrays, one of them built by
/// the language's own constructors: `poly_Cp = if hasHeatCapacity then
/// Polynomials.fitting(...) else zeros(npolHeatCapacity + 1)` is how
/// every table-based medium fits its coefficients. The constructor on
/// one side is what says the binding is an array at all, and it is as
/// cheap to see as the plain constructor is - so the judgment that
/// spares every scalar binding the dear substitution stays cheap.
fn chooses_an_array(binding: &Expr) -> bool {
    if chosen_arrays_off() {
        return false;
    }
    matches!(binding, Expr::If(_, then, other)
        if builds_an_array(then) || builds_an_array(other))
}

/// Whether a binding that picks between arrays is left unread, as it
/// was before: the switch that lets one binary give both numbers.
fn chosen_arrays_off() -> bool {
    super::lookup::table_media_held_back()
        || std::env::var_os("OXIDELICA_CHOSEN_ARRAYS_OFF").is_some()
}

/// A function named in a binding a base wrote, read with the imports of
/// that base.
///
/// Imports are not inherited, but a binding is: `TableBased` says
/// `import Modelica.Math.Polynomials` and binds `poly_lam =
/// Polynomials.fitting(...)`, and `Glycol47`, which extends it and
/// holds the binding now, has no `Polynomials` of its own in view. The
/// name means what it meant where it was written, so the bases of the
/// class asking are asked with their own imports. Only where a call is
/// being settled, and only after the class's own reading found nothing.
fn through_base_imports<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    name: &str,
    scope: &str,
    settle_calls: bool,
) -> Option<&'a ClassDef> {
    if !settle_calls || chosen_arrays_off() {
        return None;
    }
    let mut owner = *registry.get(scope)?;
    for _ in 0..MAX_DEPTH {
        let extend = owner.extends.first()?;
        let base = lookup(registry, &extend.base, &owner.name, &owner.imports)?;
        if base.name == owner.name {
            return None;
        }
        if let Some(found) = lookup(registry, name, &base.name, &base.imports) {
            return Some(found);
        }
        owner = base;
    }
    None
}

/// A settled expression that comes to a list, written out as one.
///
/// Only the few shapes a medium's constant tables are built of: a list
/// already written out, a choice whose condition has come to a number,
/// a column taken out of a matrix written with brackets, and an
/// operation element by element over lists and numbers. `invTK = if
/// TinK then 1 ./ tableViscosity[:, 1] else ...` is all four at once.
/// Anything else is not a list this can see, and says so with `None`.
fn as_list(expr: &Expr) -> Option<Expr> {
    match expr {
        Expr::Array(_) => Some(expr.clone()),
        Expr::If(condition, then, other) => match const_eval(condition, &HashMap::new())? {
            truth if truth != 0.0 => as_list(then),
            _ => as_list(other),
        },
        Expr::Index(base, subscripts) => {
            let (Expr::MatrixRows(rows), [Expr::ColonSubscript, column]) =
                (base.as_ref(), subscripts.as_slice())
            else {
                return None;
            };
            let column = const_eval(column, &HashMap::new())?;
            let at = (column as usize).checked_sub(1)?;
            let picked: Option<Vec<Expr>> = rows.iter().map(|row| row.get(at).cloned()).collect();
            Some(Expr::Array(picked?))
        }
        Expr::Elementwise(op, left, right) => {
            let list = |side: &Expr| match as_list(side) {
                Some(Expr::Array(items)) => Some(items),
                _ => None,
            };
            let items = match (list(left), list(right)) {
                (Some(l), Some(r)) if l.len() == r.len() => l
                    .into_iter()
                    .zip(r)
                    .map(|(a, b)| Expr::Bin(*op, std::sync::Arc::new(a), std::sync::Arc::new(b)))
                    .collect(),
                (Some(l), None) => l
                    .into_iter()
                    .map(|a| Expr::Bin(*op, std::sync::Arc::new(a), right.clone()))
                    .collect(),
                (None, Some(r)) => r
                    .into_iter()
                    .map(|b| Expr::Bin(*op, left.clone(), std::sync::Arc::new(b)))
                    .collect(),
                _ => return None,
            };
            Some(Expr::Array(items))
        }
        _ => None,
    }
}

pub(super) fn built_from_the_gathering(
    binding: &Expr,
    settled: &dyn Fn(&str) -> Option<f64>,
) -> Option<Expr> {
    // Every name in the shape asked of the walk that already answers
    // numbers - and answers them from a remembered table. Working out
    // the owner's whole gathering here instead would inline an IF97
    // chain for every `fill` in the library, which the clock showed
    // at once.
    let number = |expr: &Expr| -> Option<f64> {
        let mut named: HashMap<String, f64> = HashMap::new();
        let mut names = Vec::new();
        expr.for_each(&mut |inner| {
            if let Expr::Ref(name) = inner {
                names.push(name.clone());
            }
        });
        for name in names {
            let value = settled(&name)?;
            named.insert(name, value);
        }
        const_eval(expr, &named)
    };
    // A constructor scaled by a number is the constructor built and
    // every element of it scaled. The factor has to come to a number:
    // one that is itself an array is not the scalar the reading takes.
    if let Some((op, factor, built)) = scaled_constructor(binding) {
        let factor = number(factor)?;
        let built = built_from_the_gathering(built, settled)?;
        return Some(scaled(built, op, factor));
    }
    let Expr::Call(name, args) = binding else {
        return None;
    };
    let (filler, lengths) = match name.as_str() {
        "fill" => (number(args.first()?)?, args.get(1..)?),
        "zeros" => (0.0, args.get(..)?),
        "ones" => (1.0, args.get(..)?),
        _ => return None,
    };
    if lengths.is_empty() {
        return None;
    }
    let lengths: Option<Vec<i64>> = lengths
        .iter()
        .map(|length| {
            let measured = number(length)?;
            (measured.fract() == 0.0 && measured >= 0.0).then_some(measured as i64)
        })
        .collect();
    // Innermost dimension first, so `fill(v, 2, 3)` comes out two rows
    // of three the way the array layer writes one.
    let mut built = Expr::Number(filler);
    for length in lengths?.into_iter().rev() {
        built = Expr::Array(vec![built; length as usize]);
    }
    Some(built)
}

/// An array built of numbers, each element taken by `op` with a factor.
fn scaled(built: Expr, op: BinOp, factor: f64) -> Expr {
    match built {
        Expr::Array(items) => Expr::Array(
            items
                .into_iter()
                .map(|item| scaled(item, op, factor))
                .collect(),
        ),
        Expr::Number(value) => Expr::Number(match op {
            BinOp::Div => value / factor,
            _ => value * factor,
        }),
        other => other,
    }
}

/// A constant of a package the given scope is written inside.
///
/// `constant Integer nXi` belongs to the medium package, and
/// `BaseProperties`, written inside it, names it as it stands. The
/// walk goes out through the enclosing packages only: a model holding
/// a component called `nXi` says nothing about what another class of
/// it may write.
fn enclosing_constant(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<f64> {
    // Asked of every name written anywhere, and answered by gathering
    // a package's constants and working out what each comes to. Where
    // one registry stands the answer is the same every time, so it is
    // worked out once.
    if !super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        return enclosing_constant_at(registry, name, scope, depth);
    }
    // The medium a body was reached by belongs to the question: one
    // interface constant under two media is two numbers, and a first
    // asking made without a mark - the way a body is carried out to
    // the walk - would otherwise answer every later one.
    // Which road the asking came down belongs to the question as much
    // as the mark does: a parameter being settled may be answered from
    // the medium a body was reached by, and no other reader may have
    // that answer. Held in the key rather than by passing the cache
    // by, which cost the library an hour of walks it had already made.
    // And so does the instance being built, where a constant of a model
    // may stand behind the name.
    let mark = super::inlining::asked_as_mark();
    let world = super::enclosing_models::world(registry, &[scope, mark.as_str()]);
    let key = (
        name.to_string(),
        scope.to_string(),
        match SETTLING_PARAMETER.with(|on| on.get()) {
            false => mark + &world,
            true => format!("parameter|{mark}{world}"),
        },
    );
    if let Some(remembered) = NAMED.with(|named| named.borrow().get(&key).copied()) {
        return remembered;
    }
    let found = enclosing_constant_at(registry, name, scope, depth);
    NAMED.with(|named| named.borrow_mut().insert(key, found));
    found
}

thread_local! {
    /// Whether what is being settled is a parameter's value, where a
    /// number is the whole of what is wanted.
    pub(super) static SETTLING_PARAMETER: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Hold [`SETTLING_PARAMETER`] for as long as a parameter is being
/// settled, and put it back after - including where the settling left
/// by an error.
pub(super) struct SettlingParameter(bool);

impl SettlingParameter {
    pub(super) fn now() -> SettlingParameter {
        SettlingParameter(SETTLING_PARAMETER.with(|on| on.replace(true)))
    }
}

impl Drop for SettlingParameter {
    fn drop(&mut self) {
        SETTLING_PARAMETER.with(|on| on.set(self.0));
    }
}

thread_local! {
    /// What a name written inside a package came to, by name and by
    /// where it was written, under the name the body was asked as.
    pub(super) static NAMED: RefCell<HashMap<(String, String, String), Option<f64>>> =
        RefCell::new(HashMap::new());
}

/// What a package's own constants say a bare name is worth.
///
/// The body of [`enclosing_constant_at`], asked of one package rather
/// than of the chain above a scope. A record constant of a package
/// reads its fields under that package, and a field written on a
/// sibling - `R_s = R_NASA_2002/Air.MM` - names something the walk
/// outwards never reaches, because that walk starts one level up.
fn constant_of_package(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<f64> {
    // A constant of a package may be written on another of the same
    // package, and that one on a third; the settling below asks this
    // road again for each, so the chain is what the counter bounds.
    // Without it a field written on a sibling asks for the sibling,
    // which asks for the field, and the walk goes down until the
    // stack does.
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    let owner = registry
        .get(scope)
        .filter(|owner| owner.kind == ClassKind::Package)?;
    let mut constants = Vec::new();
    gather_package_constants(registry, owner, 0, &mut constants);
    let held = constants
        .iter()
        .find(|(known, _)| known == name)
        .and_then(|(_, held)| held.clone())?;
    let held = &held;
    // Only the siblings the binding actually names are settled, not
    // the package whole. `R_s = R_NASA_2002/Air.MM` wants two of
    // them; `SingleGasesData` holds twelve hundred gas records, and
    // settling those cost thirty-four thousand askings to learn one
    // gas constant.
    let mut wanted: Vec<String> = Vec::new();
    held.for_each(&mut |inner| {
        if let Expr::Ref(named) = inner {
            let head = named.split('.').next().unwrap_or(named);
            if !wanted.iter().any(|known| known == head) {
                wanted.push(head.to_string());
            }
        }
    });
    let constants: Vec<(String, Option<Expr>)> = constants
        .into_iter()
        .filter(|(known, _)| known == name || wanted.iter().any(|head| head == known))
        .collect();
    let known = gathering_settled(registry, owner, &constants, depth);
    if let Some(number) = const_eval(held, &known) {
        return Some(number);
    }
    if !list_elements_unread() && known.contains_key(name) {
        return known.get(name).copied();
    }
    // A sibling named with a dot - `Air.MM`, a field of a record
    // constant of this same package - is written relative to the
    // package and resolves nowhere else. Substituting under the
    // package is what gives it a head, and it is the road every
    // other reader of this file takes.
    let settled = substitute_at(
        held,
        registry,
        &owner.name,
        &owner.imports,
        &[],
        depth + 1,
        true,
    );
    const_eval(&settled, &known)
}

/// One field read across a package's constant array of records: the
/// field of every element, in order.
///
/// A mixture of ideal gases keeps a record per component, `constant
/// DataRecord data[:]`, and its density is `p/((X*data.R_s)*T)` - the
/// mass fractions against the gas constants, one apiece. `data[2].R_s`
/// was always read; `data.R_s` was a bare name, which the arithmetic
/// took for one number over an array of mass fractions and refused as
/// a divisor of the wrong shape. Answered only where every element is
/// a record whose field comes to a number, so a half-read list never
/// stands in for the whole one. `OXIDELICA_NO_RECORD_ARRAY_FIELDS`
/// leaves the name bare, as before, so that one binary gives both
/// numbers.
fn field_over_record_array(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_RECORD_ARRAY_FIELDS").is_some() || depth > MAX_CONSTANT_DEPTH
    {
        return None;
    }
    // A bare head only: a path is a class's, and that road is taken above.
    let (head, field) = name.split_once('.')?;
    if field.contains('.') || head.contains('[') {
        return None;
    }
    let mut prefix = scope;
    loop {
        // The free question first: this is asked of every dotted name
        // nothing else answered, and gathering a package's constants is
        // dear. Only a package that declares the head as a constant
        // array, itself or through a base, can hold one - a medium
        // inherits its `data[:]` from the mixture it extends - so every
        // other package is passed by without a gathering.
        //
        // What a package declares through its bases does not change
        // while one registry stands, and walking the bases is itself a
        // round of lookups: asked afresh of every dotted name, it was
        // 2.5 million walks and three million names on one
        // `BranchingPipes18`, none of which found anything. So the
        // package's constant arrays are named once per registry.
        let declares = |owner: &&&ClassDef| {
            constant_arrays_of(registry, owner, |names| {
                names.iter().any(|name| name == head)
            })
        };
        if let Some(owner) = registry
            .get(prefix)
            .filter(|owner| owner.kind == ClassKind::Package)
            .filter(declares)
        {
            let medium = super::inlining::asked_as_package(registry, &owner.name)
                .and_then(|under| registry.get(under.as_str()).copied());
            for package in medium.into_iter().chain(std::iter::once(*owner)) {
                let mut constants = Vec::new();
                gather_package_constants(registry, package, 0, &mut constants);
                let Some((_, binding)) = constants.iter().find(|(known, _)| known == head) else {
                    continue;
                };
                let Some(Expr::Array(items)) = binding else {
                    continue;
                };
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    let value = match item {
                        Expr::Ref(element) => class_constant_at(
                            registry,
                            &format!("{element}.{field}"),
                            &package.name,
                            &package.imports,
                            depth + 1,
                        ),
                        Expr::Call(_, args) => args
                            .iter()
                            .find_map(|arg| match arg {
                                Expr::NamedArg(named, value) if named == field => {
                                    const_eval(value, &HashMap::new())
                                }
                                _ => None,
                            })
                            .or_else(|| {
                                if record_rows_unread() {
                                    return None;
                                }
                                let value = field_of_a_value(registry, package, item, field)?;
                                let settled = substitute_at(
                                    &value,
                                    registry,
                                    &package.name,
                                    &package.imports,
                                    &[],
                                    depth + 1,
                                    true,
                                );
                                const_eval(&settled, &HashMap::new())
                            }),
                        _ => None,
                    }?;
                    values.push(Expr::Number(value));
                }
                return Some(Expr::Array(values));
            }
        }
        prefix = prefix.rsplit_once('.')?.0;
    }
}

/// [`field_over_record_array`] for a record array named with the
/// package in front: `Medium.data.MM` in a model's parameter, where
/// the bare road answers only `data.MM` written inside the package.
/// The path is resolved where it was written, and the field is then
/// asked of the package it names, which is the medium the model chose
/// rather than the interface. `FlueGas` of the media tests declares
/// `parameter MolarMass[4] MMx = Medium.data.MM` and was refused as
/// `nothing gives a value to Medium.data.MM`.
/// `OXIDELICA_NO_FIELD_ARRAY_PATHS=1` leaves the name bare, as before.
fn field_over_record_array_by_path(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_FIELD_ARRAY_PATHS").is_some() {
        return None;
    }
    let (qualified, field) = name.rsplit_once('.')?;
    let (path, head) = qualified.rsplit_once('.')?;
    if head.contains('[') || path.contains('[') {
        return None;
    }
    let package = lookup(registry, path, scope, imports)?;
    if package.kind != ClassKind::Package {
        return None;
    }
    field_over_record_array(registry, &format!("{head}.{field}"), &package.name, depth)
}

thread_local! {
    /// The constant arrays each package declares, its own and its
    /// bases', by package, for as long as one registry stands.
    pub(super) static CONSTANT_ARRAYS: RefCell<HashMap<String, std::sync::Arc<Vec<String>>>> =
        RefCell::new(HashMap::new());
}

/// Hand the names of the constant arrays a package declares, itself or
/// through a base, to `ask`.
///
/// Keyed by the package alone, which is bounded by the registry: the
/// answer depends on nothing but the package and what it extends, and
/// both stand still while the registry does. Outside a standing
/// registry nothing is remembered.
fn constant_arrays_of<T>(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    ask: impl FnOnce(&[String]) -> T,
) -> T {
    let is_array =
        |held: &Component| held.variability == Variability::Constant && !held.dimensions.is_empty();
    // What a class writes for itself is among what it inherits, the
    // way a declaration replaces a base's of the same name.
    let work_out = || -> Vec<String> {
        let named = |held: &Component| is_array(held).then(|| held.name.clone());
        match owner.extends.is_empty() {
            true => owner.components.iter().filter_map(named).collect(),
            false => super::inlining::with_inherited_components(owner, registry)
                .iter()
                .filter_map(named)
                .collect(),
        }
    };
    if !super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        return ask(&work_out());
    }
    let known = CONSTANT_ARRAYS.with(|held| held.borrow().get(owner.name.as_str()).cloned());
    let names = match known {
        Some(names) => names,
        None => {
            let names = std::sync::Arc::new(work_out());
            CONSTANT_ARRAYS.with(|held| {
                held.borrow_mut()
                    .insert(owner.name.clone(), std::sync::Arc::clone(&names))
            });
            names
        }
    };
    ask(&names)
}

/// Whether a gathered constant's own binding is spelled in the terms of
/// the class that wrote it. `OXIDELICA_NO_WRITER_SPELLING` leaves it as
/// written, as before, so that one binary gives both numbers.
fn writer_spelling_open() -> bool {
    std::env::var_os("OXIDELICA_NO_WRITER_SPELLING").is_none()
}

/// Whether a package's own constants are to be left out of the walk
/// for a bare name. `OXIDELICA_NO_OWN_SIBLINGS` is kept so that one
/// binary can be measured against itself over the whole library.
fn own_siblings_off() -> bool {
    std::env::var_os("OXIDELICA_NO_OWN_SIBLINGS").is_some()
}

/// See [`enclosing_constant`]; this is the walk itself.
fn enclosing_constant_at(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    depth: usize,
) -> Option<f64> {
    // The scope itself first, where it is a package. A record constant
    // of a package has its fields read under that package - `R_s =
    // R_NASA_2002/Air.MM` is written in `SingleGasesData` and names a
    // constant of it with no path at all - and a walk that begins one
    // level up never looks at the package the name was written in. The
    // gas constant of every NASA ideal gas is written that way, which
    // is what left nineteen fluid models asking for a `data.R_s`
    // nothing gives a value to. Only where the package has something
    // to say: the walk outwards is what answers otherwise, and it is
    // left exactly as it was.
    if !own_siblings_off() {
        if let Some(value) = constant_of_package(registry, name, scope, depth) {
            return Some(value);
        }
    }
    let mut prefix = scope;
    while let Some((head, _)) = prefix.rsplit_once('.') {
        let holder = registry.get(head);
        if let Some(answer) = holder.and_then(|holder| {
            super::enclosing_models::constant_of_model(registry, holder, name, depth)
        }) {
            return match answer {
                Some(Expr::Number(value)) => Some(value),
                _ => None,
            };
        }
        if let Some(owner) = holder.filter(|owner| owner.kind == ClassKind::Package) {
            let mut constants = Vec::new();
            gather_package_constants(registry, owner, 0, &mut constants);
            // What the gathering found is the answer: it walked the
            // bases in order of nearness and took what each level's
            // `extends` said about the level below. Asking the path
            // again would land on the declaration in the interface,
            // which for a medium's `reference_h` says nothing at all.
            if let Some((_, held)) = constants.iter().find(|(known, _)| known == name) {
                // The mark first, where one stands and descends from
                // this package. One text, two gatherings: `nXi = if
                // fixedX then 0 else if reducedX or nS == 1 then nS-1
                // else nS` is the same line under the interface and
                // under a medium, and it settles against different
                // siblings - `nS` is 1 at the interface and 2 under
                // MoistAir. Gating on the binding being *absent*
                // answers the interface's default for every medium
                // whose own numbers differ, which is silent and wrong
                // rather than loud and wrong.
                //
                // Whatever the interface itself says. Where a medium
                // stands on the mark and descends from this package,
                // the interface's value is not the answer at all:
                // `reference_T` is `298.15` in `PartialMedium` and
                // `278.15` in the cold water that extends it, and the
                // body of `density_pTX` took the first - the mark
                // declined for the unit and the walk went on to fold
                // the interface's digit - turning `T - reference_T` at
                // the reference into twenty kelvin and the density
                // half a percent wrong. So the mark answers as it does
                // for a name the interface leaves without a value: the
                // medium's digit where a digit is wanted, and nothing
                // where the unit has to be kept, which leaves the mint
                // to make the medium's name with its unit.
                let medium_stands = !interface_digit_kept()
                    && super::inlining::asked_as_package(registry, &owner.name).is_some();
                if medium_stands {
                    return asked_as_constant(registry, name, &owner.name, depth);
                }
                if let Some(answer) = asked_as_constant(registry, name, &owner.name, depth) {
                    return Some(answer);
                }
                let Some(held) = held else {
                    // An interface declares the name and says nothing
                    // about it - `constant SpecificEnthalpy
                    // reference_h` of `PartialLinearFluid` - because
                    // whoever extends it is meant to. The medium the
                    // model wrote is on the asked-as mark, and its own
                    // gathering holds the value the `extends` gave.
                    return asked_as_constant(registry, name, &owner.name, depth);
                };
                // A value written on this package's other constants -
                // `nXi = if reducedX then nS - 1 else nS` - is worked
                // out against the gathering itself, which knows what
                // each of them came to for this package. Reading them
                // by path would ask the interface again.
                // One built on another settles a round later, so the
                // rounds run until nothing new comes of them.
                let known = gathering_settled(registry, owner, &constants, depth);
                if !list_elements_unread() && known.contains_key(name) {
                    return known.get(name).copied();
                }
                let settled = const_eval(held, &known).or_else(|| {
                    let settled = substitute_at(
                        held,
                        registry,
                        &owner.name,
                        &owner.imports,
                        &[],
                        depth + 1,
                        true,
                    );
                    const_eval(&settled, &known)
                });
                return settled;
            }
        }
        prefix = head;
    }
    // Nowhere above the body declares it. A medium's own constant may
    // be declared below the interface the body is written in -
    // `d_const` belongs to `PartialSimpleMedium`, and a body of
    // `PartialMedium` reads it - so the walk outwards passes it by
    // altogether. The medium the call was written under is the one
    // place it stands, and the mark is holding that name.
    asked_as_constant(registry, name, scope, depth)
}

thread_local! {
    /// The constants minted as parameters of the flat model, by the
    /// name they were given, with the value and the unit they were
    /// declared with.
    ///
    /// A medium's `cp_const` cannot be folded into an equation - the
    /// number loses the unit, and the dimensional layer then reads
    /// joules per kilogram against kelvin - so on the road where
    /// nothing folds it becomes a name instead: one parameter per
    /// medium, since two components redeclaring one medium mean one
    /// number.
    pub(super) static MINTED: RefCell<HashMap<String, (f64, Option<String>)>> =
        RefCell::new(HashMap::new());
}

/// Whether a name is one this pass minted.
pub(super) fn is_minted(name: &str) -> bool {
    // The cheap judgments first: this is asked of every name the
    // flattener writes. Nothing minted at all is true of every model
    // with no medium in it, and a minted name is a whole path, so one
    // with no dot cannot be one.
    if !ANY_MINTED.with(|any| any.get()) || !name.contains('.') {
        return false;
    }
    MINTED.with(|held| held.borrow().contains_key(name))
}

thread_local! {
    /// The askings that came to nothing, by the name they would have
    /// been minted under.
    pub(super) static REFUSED_MINT: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
    /// Whether anything has been minted since the registry stood.
    pub(super) static ANY_MINTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What has been minted so far, for the flat model to take up.
pub(super) fn minted_constants() -> Vec<(String, f64, Option<String>)> {
    MINTED.with(|held| {
        let mut out: Vec<(String, f64, Option<String>)> = held
            .borrow()
            .iter()
            .map(|(name, (value, unit))| (name.clone(), *value, unit.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    })
}

/// The unit a package's constant was declared with, its bases
/// included: the reason for minting at all, so it is read from the
/// declaration rather than guessed from the name.
fn declared_unit(
    registry: &HashMap<&str, &ClassDef>,
    package: &str,
    name: &str,
    depth: usize,
) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    let class = registry.get(package)?;
    if let Some(held) = class.components.iter().find(|held| held.name == name) {
        if let Some(unit) = &held.unit {
            return Some(unit.clone());
        }
        // A type alias carries it: `type SpecificHeatCapacity =
        // Real(unit = "J/(kg.K)")` is how the library says what a
        // quantity is, and the declaration names only the alias.
        // A type alias carries the unit, and an alias may name
        // another: `SpecificHeatCapacity = SI.SpecificHeatCapacity`
        // of the media library says nothing itself and everything one
        // step along. The walk follows until an alias says a unit or
        // names nothing further.
        let mut named = held.type_name.clone();
        let mut scope = package.to_string();
        for _ in 0..MAX_DEPTH {
            let Some(found) = lookup(registry, &named, &scope, &class.imports) else {
                break;
            };
            if let Some(unit) = &found.alias_unit {
                return Some(unit.clone());
            }
            let Some((next, _)) = &found.alias_of else {
                break;
            };
            if next == &named {
                break;
            }
            named = next.clone();
            scope = found.name.clone();
        }
    }
    for extend in &class.extends {
        let base = lookup(registry, &extend.base, package, &class.imports)?;
        if let Some(unit) = declared_unit(registry, &base.name, name, depth + 1) {
            return Some(unit);
        }
    }
    None
}

/// A constant array asked of the medium a body was called under.
///
/// The array twin of [`mint_asked_as_constant`]. A media function is
/// written in `PartialMedium` and called as `Medium.setState_pTX`, and
/// its body reads `X_default`. By scope that name is the interface's
/// `fill(1/nX, nX)` with no `nX` behind it; the medium the model named
/// is the one place `nX` and `reference_X` stand. So where the scope
/// walk found nothing, the medium on the mark is asked the same
/// question - `constant_array_of_package` - and answers it with the
/// length the interface could not give.
///
/// Unlike the scalar twin this mints no name: an array folds to its
/// elements and carries no unit a later layer must keep, so what it
/// finds is the value itself.
fn asked_as_constant_array(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    owner: &str,
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    // The same first gate the scalar twin uses: no mark, no medium to
    // ask, and that read excludes every model with no medium in it -
    // most of them - for the price of a thread-local peek.
    if super::inlining::asked_as_mark().is_empty() {
        return None;
    }
    let owner = match registry
        .get(owner)
        .is_some_and(|held| held.kind == ClassKind::Package)
    {
        true => owner,
        false => owner.rsplit_once('.').map(|(head, _)| head)?,
    };
    let under = super::inlining::asked_as_package(registry, owner)?;
    let medium = registry.get(under.as_str())?;
    constant_array_of_package(registry, medium, name, depth + 1)
}

/// A medium's constant as a name of the flat model rather than a
/// number, where the road it is on cannot carry a number.
///
/// The name is `{medium}.{constant}`: one per medium, because two
/// components redeclaring the same medium mean the same number, and
/// the mark is what the flattener already carries to tell two media
/// apart.
fn mint_asked_as_constant(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    owner: &str,
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    // The gate, before anything is looked up. Every bare name the
    // substitution could not answer arrives here - locals, variables,
    // the whole flat vocabulary of a library - and only a constant of
    // the medium on the mark can ever be minted. No mark, no
    // candidate: that read excludes every model with no medium in it,
    // which is most of them, for the price of a thread-local peek.
    //
    // A cache was tried first and was the wrong cure: it remembers a
    // miss for every name a library ever writes, which is unbounded,
    // and pays a hash on each one anyway.
    if super::inlining::asked_as_mark().is_empty() {
        return None;
    }

    let owner = match registry
        .get(owner)
        .is_some_and(|held| held.kind == ClassKind::Package)
    {
        true => owner,
        false => owner.rsplit_once('.').map(|(head, _)| head)?,
    };
    let under = super::inlining::asked_as_package(registry, owner)?;
    // The second gate, and the one that matters: a name already minted
    // under this medium is answered from the ledger. `T_default` of a
    // water medium was asked sixty thousand times over one model, and
    // each asking gathered the medium's whole basket to say the same
    // thing. The ledger is bounded by what it holds - one entry per
    // constant per medium - unlike a table of everything that is not
    // one.
    let minted = super::enclosing_models::name_here(format!("{under}.{name}"));
    if let Some(held) = MINTED.with(|held| held.borrow().get(&minted).cloned()) {
        return held.1.is_some().then_some(Expr::Ref(minted));
    }
    // And the refusals, remembered under the same key. Most names
    // asked here are not candidates - no unit, or no value under this
    // medium - and each such asking gathers the medium's whole basket
    // to say so. The key is bounded the same way the ledger is: a
    // name of one medium's basket, not a name of everything a library
    // writes, which is what made a cache the wrong cure the first
    // time it was reached for.
    if REFUSED_MINT.with(|held| held.borrow().contains(&minted)) {
        return None;
    }
    // The unit first, and the value after. Without a unit there is
    // nothing a name buys over a digit, so such a name is not a
    // candidate at all - and asking the declaration is a walk over
    // one class where asking the value gathers a whole package.
    // `T_default` is the name that made this the order: unitless,
    // asked forty thousand times over one model, and each asking
    // built the medium's basket to answer nothing.
    let refuse = |minted: &str| {
        REFUSED_MINT.with(|held| held.borrow_mut().insert(minted.to_string()));
        None::<Expr>
    };
    let Some(unit) = declared_unit(registry, &under, name, 0) else {
        return refuse(&minted);
    };
    let Some(value) =
        class_constant_at(registry, &format!("{under}.{name}"), &under, &[], depth + 1)
    else {
        // No number, and the name is a constant of the medium all the
        // same. Refusing here used to let the bare name travel on into
        // the flat model, where nothing declares it: `reference_h` of
        // a linear water medium is bound to a call on the steam tables
        // that the arithmetic cannot fold, so the mint said no and the
        // name arrived with its prefix gone. What the model then met
        // was `nothing gives a value to reference_h`, which names a
        // thing no model ever wrote.
        //
        // A name shortened to its tail is a guess. The binding is what
        // the dotted road hands on in the same spot, and the medium on
        // the mark is the class under which to read it, so it is read
        // there rather than dropped.
        return class_constant_binding_at(
            registry,
            &format!("{under}.{name}"),
            &under,
            &[],
            depth + 1,
        )
        .or_else(|| refuse(&minted));
    };
    MINTED.with(|held| {
        held.borrow_mut()
            .insert(minted.clone(), (value, Some(unit)))
    });
    ANY_MINTED.with(|any| any.set(true));
    Some(Expr::Ref(minted))
}

thread_local! {
    /// Whether what is being substituted is an equation of a model,
    /// the one road on which a constant found by walking outwards may
    /// become a name instead of a digit.
    static ON_EQUATION_ROAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Hold [`ON_EQUATION_ROAD`] for as long as an equation is being
/// substituted, and put it back after.
pub(super) struct EquationRoad(bool);

impl EquationRoad {
    pub(super) fn now() -> EquationRoad {
        EquationRoad(ON_EQUATION_ROAD.with(|on| on.replace(true)))
    }
}

impl Drop for EquationRoad {
    fn drop(&mut self) {
        ON_EQUATION_ROAD.with(|on| on.set(self.0));
    }
}

/// Whether a constant found by walking out of an equation's class may
/// be minted. `OXIDELICA_NO_ENCLOSING_MINT=1` closes the road, so that
/// one binary can be measured both ways.
fn enclosing_mint_open() -> bool {
    !ENCLOSING_MINT_HELD.with(std::cell::Cell::get)
        && std::env::var_os("OXIDELICA_NO_ENCLOSING_MINT").is_none()
}

thread_local! {
    /// Whether this thread asked for the enclosing mint to be held
    /// back - what a test does to see the refusal it replaces.
    static ENCLOSING_MINT_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Hold the enclosing mint back on this thread until the guard is
/// dropped. The environment switch is one for the whole process; a
/// test running beside others needs one of its own.
pub fn hold_back_enclosing_mint_here() -> EnclosingMintGuard {
    ENCLOSING_MINT_HELD.with(|held| held.set(true));
    EnclosingMintGuard(())
}

/// Puts the enclosing mint back where it was.
pub struct EnclosingMintGuard(());

impl Drop for EnclosingMintGuard {
    fn drop(&mut self) {
        ENCLOSING_MINT_HELD.with(|held| held.set(false));
    }
}

/// A constant a model's equation names bare, found in a package the
/// class is written inside, as a name of the flat model rather than a
/// digit.
///
/// The twin of [`mint_asked_as_constant`] for the other road a medium's
/// constant reaches an equation by. `u = h - reference_p/d` is written
/// in `BaseProperties` of a table-based medium, and `reference_p` is the
/// medium's own: the walk outwards finds `1.013e5` and a digit is what
/// it used to hand back. The digit is dimensionless, so the check read
/// `1.013e5/d` as cubic metres per kilogram against the joules per
/// kilogram of `h` - a model refused for an equation that is right,
/// with the unit the declaration gives `reference_p` in plain view.
///
/// Only on the equation road, where nothing folds what it is handed:
/// a parameter, a length or a condition wants the number, and a name
/// there would take away an answer the compiler had. Only for a
/// constant declared with a unit, since a name buys nothing over a
/// digit otherwise. And only where the name says one number: the
/// medium on the mark when one stands, the package that declares the
/// constant when not, and never a name already standing for another
/// value - that is two media under one name, and the digit is kept.
fn mint_enclosing_constant(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    scope: &str,
    value: f64,
) -> Option<Expr> {
    if !ON_EQUATION_ROAD.with(|on| on.get())
        || SETTLING_PARAMETER.with(|on| on.get())
        || !super::lookup::REGISTRY_STANDS.with(|stands| stands.get())
        || !enclosing_mint_open()
    {
        return None;
    }
    // The package that answered: the nearest one enclosing the scope
    // whose gathering holds the name, which is the walk
    // `enclosing_constant_at` made.
    let mut owner = None;
    let mut at = scope;
    while !at.is_empty() {
        let holder = registry.get(at);
        if at != scope {
            if let Some(found) =
                holder.filter(|f| super::enclosing_models::declares(registry, f, name))
            {
                owner = Some(found.name.clone());
                break;
            }
        }
        if let Some(found) = holder.filter(|found| found.kind == ClassKind::Package) {
            let mut constants = Vec::new();
            gather_package_constants(registry, found, 0, &mut constants);
            if constants.iter().any(|(known, _)| known == name) {
                owner = Some(found.name.clone());
                break;
            }
        }
        at = at.rsplit_once('.').map_or("", |(head, _)| head);
    }
    let owner = owner?;
    let under = super::inlining::asked_as_package(registry, &owner).unwrap_or(owner);
    let unit = declared_unit(registry, &under, name, 0)?;
    if unit.is_empty() || unit == "1" {
        return None;
    }
    let minted = super::enclosing_models::name_here(format!("{under}.{name}"));
    let agrees = MINTED.with(|held| {
        let mut held = held.borrow_mut();
        match held.get(&minted) {
            Some((known, _)) => *known == value,
            None => {
                held.insert(minted.clone(), (value, Some(unit)));
                true
            }
        }
    });
    if !agrees {
        return None;
    }
    ANY_MINTED.with(|any| any.set(true));
    Some(Expr::Ref(minted))
}

/// The same name asked of the package a body was reached by.
///
/// A medium's function is written in the interface, and a constant it
/// reads is declared there without a value: the value stands in the
/// `extends` of whichever medium the model chose. Only that call chain
/// knows the choice, and it carries it on the asked-as mark; the
/// registry cannot be asked which subclass a model wrote.
///
/// Guarded the way every other reader of the mark is guarded: the mark
/// must descend from the package that declared the name, or it says
/// nothing about it.
fn asked_as_constant(
    registry: &HashMap<&str, &ClassDef>,
    name: &str,
    owner: &str,
    depth: usize,
) -> Option<f64> {
    if depth > MAX_CONSTANT_DEPTH {
        return None;
    }
    // Only where a number is what is wanted. A constant of a medium
    // carries a unit, and the number that replaces it does not: fold
    // `cp_const` into `h = cp_const*T` and the dimensional layer reads
    // kelvin against joules per kilogram and refuses a sound model.
    // A parameter asking to be evaluated before the run has no such
    // reader - it wants the digit or nothing - so that is the one
    // road this answers on.
    let settling = SETTLING_PARAMETER.with(|on| on.get());
    // The package the asking was made from: a body's scope is the
    // function, and what the mark has to descend from is the package
    // that holds it.
    let owner = match registry
        .get(owner)
        .is_some_and(|held| held.kind == ClassKind::Package)
    {
        true => owner,
        false => owner.rsplit_once('.').map(|(head, _)| head)?,
    };
    let under = super::inlining::asked_as_package(registry, owner)?;
    // Off the settling road, only a constant with no unit may fold.
    // The whole reason to hold a medium's constant back is the unit
    // it carries: fold `cp_const` into `h = cp_const*T` and the
    // dimensional layer reads kelvin against joules per kilogram and
    // refuses a sound model. A count has no unit and no such reader -
    // `nX` is how many substances there are - and a body branching on
    // `size(X, 1) == nX` needs the number where it stands, which is
    // the medium on the mark rather than the interface it is written
    // in. So the gate asks the declaration rather than the road: with
    // a unit, the settling road only; without one, wherever asked.
    if !settling && declared_unit(registry, &under, name, 0).is_some() {
        return None;
    }
    class_constant_at(registry, &format!("{under}.{name}"), &under, &[], depth + 1)
}

/// Whether a constant the interface gives a value is folded as the
/// interface's digit where a medium stands on the mark, as it was
/// before: `OXIDELICA_INTERFACE_DIGIT=1` keeps the old road, so that
/// one binary can give both numbers.
fn interface_digit_kept() -> bool {
    std::env::var_os("OXIDELICA_INTERFACE_DIGIT").is_some()
}

/// `OXIDELICA_INTERFACE_ARRAY=1` reads a constant array by scope alone
/// again, the interface's list before the medium's, so that one binary
/// can be measured both ways.
fn interface_array_kept() -> bool {
    std::env::var_os("OXIDELICA_INTERFACE_ARRAY").is_some()
}

#[cfg(test)]
mod lists {
    use super::*;

    fn n(value: f64) -> Expr {
        Expr::Number(value)
    }

    fn table() -> Expr {
        Expr::MatrixRows(vec![vec![n(1.0), n(2.0)], vec![n(3.0), n(4.0)]])
    }

    fn column(which: f64) -> Expr {
        Expr::Index(
            std::sync::Arc::new(table()),
            vec![Expr::ColonSubscript, n(which)],
        )
    }

    /// Every shape a medium's table constants are built of, and each
    /// way one of them fails to be a list.
    #[test]
    fn a_settled_expression_is_written_out_as_the_list_it_comes_to() {
        let listed = |expr: &Expr| as_list(expr).map(|list| list.describe());
        assert_eq!(listed(&column(2.0)), Some("{2, 4}".to_string()));
        // A column the table does not have, one numbered nothing, and
        // one numbered by a name.
        assert_eq!(listed(&column(3.0)), None);
        assert_eq!(listed(&column(0.0)), None);
        let by_name = Expr::Index(
            std::sync::Arc::new(table()),
            vec![Expr::ColonSubscript, Expr::Ref("k".into())],
        );
        assert_eq!(listed(&by_name), None);
        // A row rather than a column is not one of these.
        let row = Expr::Index(
            std::sync::Arc::new(table()),
            vec![n(1.0), Expr::ColonSubscript],
        );
        assert_eq!(listed(&row), None);

        // Element by element, the list on either side or both.
        let over = |l: Expr, r: Expr| {
            Expr::Elementwise(BinOp::Div, std::sync::Arc::new(l), std::sync::Arc::new(r))
        };
        assert!(listed(&over(n(1.0), column(1.0))).is_some());
        assert!(listed(&over(column(1.0), n(2.0))).is_some());
        assert!(listed(&over(column(1.0), column(2.0))).is_some());
        assert_eq!(listed(&over(n(1.0), n(2.0))), None);
        let short = Expr::Array(vec![n(1.0)]);
        assert_eq!(listed(&over(short, column(1.0))), None);

        // A choice goes the way its condition settled, and an unsettled
        // one is no list.
        let pick = |c: Expr| {
            Expr::If(
                std::sync::Arc::new(c),
                std::sync::Arc::new(column(1.0)),
                std::sync::Arc::new(Expr::Array(vec![n(9.0)])),
            )
        };
        assert_eq!(listed(&pick(Expr::Bool(true))), Some("{1, 3}".to_string()));
        assert_eq!(listed(&pick(Expr::Bool(false))), Some("{9}".to_string()));
        assert_eq!(listed(&pick(Expr::Ref("c".into()))), None);
        assert_eq!(listed(&Expr::Ref("c".into())), None);
    }

    #[test]
    fn a_choice_is_an_array_only_where_one_side_is_built_as_one() {
        let zeros = Expr::Call("zeros".into(), vec![n(2.0)]);
        let call = Expr::Call("fitting".into(), vec![]);
        let choice = |a: Expr, b: Expr| {
            Expr::If(
                std::sync::Arc::new(Expr::Bool(true)),
                std::sync::Arc::new(a),
                std::sync::Arc::new(b),
            )
        };
        assert!(chooses_an_array(&choice(call.clone(), zeros.clone())));
        assert!(chooses_an_array(&choice(zeros, call.clone())));
        assert!(!chooses_an_array(&choice(call.clone(), n(1.0))));
        assert!(!chooses_an_array(&call));
        let _held = super::super::lookup::hold_back_table_media_here();
        assert!(!chooses_an_array(&choice(
            call,
            Expr::Call("zeros".into(), vec![n(2.0)])
        )));
    }
}

#[cfg(test)]
mod record_array_fields {
    use super::*;

    /// A dotted name nothing else answered is asked whether it is a
    /// field over a package's constant array of records, and the asking
    /// walks the package's bases to find out what arrays it holds. That
    /// walk is a round of lookups, and made afresh for every name it
    /// cost the library 7.7% more names looked up than the whole of the
    /// rest of the work: 2.5 million askings on one `BranchingPipes18`,
    /// not one of which found an array. While a registry stands, the
    /// second asking about the same package costs no lookup at all.
    #[test]
    fn a_packages_constant_arrays_are_worked_out_once_while_the_registry_stands() {
        let classes = crate::parser::parse_file(
            "package L \
               partial package Base constant Real v[2] = {1, 2}; end Base; \
               partial package Mid extends Base; constant Real j = 3; end Mid; \
               package P extends Mid; end P; \
             end L;",
        )
        .unwrap();
        let registry: HashMap<&str, &ClassDef> =
            classes.iter().map(|c| (c.name.as_str(), c)).collect();
        let _standing = super::super::lookup::StandingNames::open();
        let asked = || super::super::lookup::counts().0;
        let before = asked();
        assert_eq!(field_over_record_array(&registry, "r.a", "L.P", 0), None);
        let first = asked() - before;
        assert!(first > 0, "the first asking walks the bases");
        let before = asked();
        assert_eq!(field_over_record_array(&registry, "r.b", "L.P", 0), None);
        assert_eq!(asked() - before, 0, "the second asking is remembered");
        // And what is remembered is the arrays the bases declare, so a
        // head the package does hold is still recognised.
        assert!(constant_arrays_of(&registry, registry["L.P"], |names| {
            names.iter().any(|name| name == "v")
        }));
    }
}

/// A local of a function body whose declaration gives it a unit and
/// whose value is a number fixed by the body alone.
///
/// `SI.MagneticFluxDensity unitT = 1` of the Everett function is how a
/// body says "one tesla", and folded into the equation the call
/// becomes it was a bare 1: the dimensional layer then read tesla
/// against nothing and refused a sound model. The digit lost what the
/// declaration said, so on the road where nothing folds, the local
/// becomes a name the flat model declares with its unit - the same
/// carrier a medium's constant already travels in. The name is the
/// class's path and the local's, which says one number only because
/// the value is asked to hold no name at all.
/// `OXIDELICA_NO_LOCAL_UNIT_MINT` folds the digit as before.
pub(super) fn mint_local_constant(owner: &str, name: &str, value: f64, unit: &str) -> Option<Expr> {
    if unit.is_empty()
        || unit == "1"
        || !ON_BODY_ROAD.with(|on| on.get())
        || SETTLING_PARAMETER.with(|on| on.get())
        || !super::lookup::REGISTRY_STANDS.with(|stands| stands.get())
        || std::env::var_os("OXIDELICA_NO_LOCAL_UNIT_MINT").is_some()
    {
        return None;
    }
    let minted = super::enclosing_models::name_here(format!("{owner}.{name}"));
    let agrees = MINTED.with(|held| {
        let mut held = held.borrow_mut();
        match held.get(&minted) {
            Some((known, _)) => *known == value,
            None => {
                held.insert(minted.clone(), (value, Some(unit.to_string())));
                true
            }
        }
    });
    if !agrees {
        return None;
    }
    ANY_MINTED.with(|any| any.set(true));
    Some(Expr::Ref(minted))
}

/// The unit a declaration gives, written on it or carried by the type
/// alias it names, followed along aliases of aliases.
pub(super) fn unit_of_declaration(
    registry: &HashMap<&str, &ClassDef>,
    component: &Component,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    if let Some(unit) = &component.unit {
        return Some(unit.clone());
    }
    let mut named = component.type_name.clone();
    let mut scope = scope.to_string();
    let mut imports = imports.to_vec();
    for _ in 0..MAX_DEPTH {
        let found = lookup(registry, &named, &scope, &imports)?;
        if let Some(unit) = &found.alias_unit {
            return Some(unit.clone());
        }
        let (next, _) = found.alias_of.as_ref()?;
        if next == &named {
            return None;
        }
        named = next.clone();
        scope = found.name.clone();
        imports = found.imports.clone();
    }
    None
}

thread_local! {
    /// Whether the call being inlined stands in an equation of a model,
    /// where what the body hands back is not folded any further.
    static ON_BODY_ROAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Hold [`ON_BODY_ROAD`] while an equation's calls are inlined, and
/// put it back after. Apart from [`EquationRoad`], which opens the
/// medium's mint and is held only while the equation's own names are
/// substituted: a body's locals and a medium's constants are two
/// carriers, and opening one is no reason to open the other.
pub(super) struct BodyRoad(bool);

impl BodyRoad {
    pub(super) fn now() -> BodyRoad {
        BodyRoad(ON_BODY_ROAD.with(|on| on.replace(true)))
    }
}

impl Drop for BodyRoad {
    fn drop(&mut self) {
        ON_BODY_ROAD.with(|on| on.set(self.0));
    }
}
