//! Flattening: instantiate a hierarchical class tree into a flat
//! [`Model`] of `Real` components and equations.
//!
//! - Components of user types (models/connectors) expand recursively;
//!   flat names are dotted paths (`r1.p.v`).
//! - Modifiers (`Resistor r(R = 100)`) override the binding of the
//!   named child component; modifier expressions are evaluated in the
//!   parent scope.
//! - `extends Base(...)` merges the base class into the current one.
//! - `connect(a, b)` joins connector instances into connection sets:
//!   potential variables become equalities, `flow` variables sum to
//!   zero; unconnected flow variables are forced to zero.
//! - `redeclare` replaces the type of a `replaceable` declaration
//!   further down, checked against its `constrainedby` interface.
//! - `outer` declarations create no variables: their references point at
//!   the nearest enclosing `inner` instance of the same name.
//! - A component with a false `if` condition is left out, and so are the
//!   `connect` statements that mention it.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

/// Maximum instantiation depth (guards against recursive classes).
mod algorithms;
mod arrays;
mod builtins;
mod carried;
mod clocks;
mod components;
mod connections;
mod constants;
mod constrained_packages;
pub(crate) mod enclosing_models;
mod equations;
mod extents;
mod external;
mod files;
mod function_rules;
mod heirs_packages;

/// The file a `modelica://` URI names, for the library tests: they ask
/// whether a resource is read from the library that was named, and
/// that question is answered here rather than where they live.
#[cfg(test)]
pub(crate) fn resource_for_test(uri: &str) -> Option<String> {
    external::resource_named(uri)
}
mod grids;
mod impure;
mod inheritance;
mod inlining;
mod instantiate;
mod lookup;
mod machines;
mod names;
mod operators;
mod partitions;
mod record_fields;
mod record_overrides;
mod restrictions;
pub(crate) use restrictions::{attribute_of, modifiers_unheld};
pub(crate) use stands_in::constraints_unmet;

/// Whether a `break` may name one element twice or one that is modified
/// beside it, and `each` stand before an attribute of a scalar:
/// `OXIDELICA_BREAKS_UNHELD=1`, the old reading.
pub(crate) fn breaks_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_BREAKS_UNHELD").is_some())
}

/// Whether `redeclare type` is refused in a modifier and unheard in the
/// body of a package: `OXIDELICA_REDECLARED_TYPES_UNHEARD=1`, as before.
pub(crate) fn redeclared_types_unheard() -> bool {
    static UNHEARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHEARD.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARED_TYPES_UNHEARD").is_some())
}

/// Whether the `constrainedby` of a redeclaration is read and dropped:
/// `OXIDELICA_REDECLARED_CONSTRAINTS_UNHEARD=1`, as before.
pub(crate) fn redeclared_constraints_unheard() -> bool {
    static UNHEARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHEARD.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARED_CONSTRAINTS_UNHEARD").is_some())
}

/// Whether a class redeclared in a body keeps the bare names of the
/// values written on it, and a `replaceable` short class of a package is
/// a second name nobody replaces: `OXIDELICA_BODY_VALUES_BARE=1` and
/// `OXIDELICA_REPLACEABLE_SHORT_UNHEARD=1`, as before.
pub(crate) fn body_values_bare() -> bool {
    static BARE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BARE.get_or_init(|| std::env::var_os("OXIDELICA_BODY_VALUES_BARE").is_some())
}

/// Whether a class redeclared in the `extends` of a package loses the
/// modifiers it was given there, and a short class of a package its
/// `constrainedby`: `OXIDELICA_HANDED_CLASSES_BARE=1`, as before.
pub(crate) fn handed_classes_bare() -> bool {
    static BARE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BARE.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_CLASSES_BARE").is_some())
}
mod scoping;
mod shapes;
mod stands_in;
mod statements;
mod strings;
mod table_files;
mod table_rules;
mod tables;
#[cfg(test)]
mod tests;

pub use carried::{
    hold_back_carried_mark_here, hold_back_fold_outside_here, CarriedMarkGuard, FoldOutsideGuard,
};
pub use components::{hold_back_sizing_fallback_here, SizingFallbackGuard};
pub use constants::{hold_back_enclosing_mint_here, EnclosingMintGuard};
pub use lookup::{
    counts as name_counts, hold_back_components_here, hold_back_table_media_here,
    ComponentMemberGuard, TableMediaGuard, Trail,
};
/// Working an expression of this class out where it stands: the array
/// layer, with the class's names, shapes and loop variables in view.
type ExpandHere<'a> = dyn Fn(&Expr, &HashMap<String, f64>) -> Result<Value, String> + 'a;

pub(crate) use arrays::deep_matrix_open;
pub(crate) use names::const_eval;
pub use table_files::table_in_file as read_table_file;
pub use table_files::table_in_file_as as read_table_file_as;
pub use table_files::Csv;

use algorithms::*;
use arrays::*;
use clocks::*;
use connections::*;
use constants::*;
use extents::*;
use inheritance::*;
use instantiate::*;
use lookup::*;
use names::*;
use operators::*;
use scoping::*;
use strings::*;

/// Maximum instantiation depth (guards against recursive classes).
const MAX_DEPTH: usize = 32;

/// How many nodes of equations one flat model may come to.
///
/// The other ceilings of this pass watch recursion and a loop;
/// nothing watched volume, and a phase whose work is not bounded by
/// something the compiler already holds is a wager on which models
/// happen to be in the corpus. Nodes are what it holds, and what
/// actually grows.
///
/// The number is four times the corpus maximum, measured rather than
/// chosen: `MultiBody.Examples.Loops.Fourbar2` comes to 2,196,724 and
/// is the largest of 1043 models, so nothing that reads today comes
/// near this. It is deliberately not set close to that maximum,
/// because the measurement showed the models above a million are
/// there for an annotation - the label drawn on an axis of the
/// world's frame - rather than for their mechanism, and a ceiling
/// tight against them would be a ceiling set by a drawing.
///
/// That maximum was taken over the corpus as the main check measures
/// it, and the main check leaves the three giants of
/// `scripts/heavy_models.txt` out - so the sample it came from was one
/// with its tail cut off, and a calibration that says nothing about
/// the largest models of the library is a calibration that is silent
/// about its own edge. The three were measured separately with the
/// same counter, 2026-09-20: `Spice3BenchmarkFourBitBinaryAdder`
/// 742,801 nodes, its `.FOURBIT` 741,752 and its `.TWOBIT` 370,730.
/// They are dear to run rather than large to flatten - a third of
/// Fourbar2 apiece - so the tail does not press this ceiling either.
///
/// `OXIDELICA_MAX_NODES` overrides it, which is how the test reaches
/// the refusal without building a model of millions of nodes.
const MAX_NODES: usize = 8_000_000;

/// What tooling needs to know about a class to draw it: its connector
/// ports and its parameters, inherited members included.
#[derive(Debug, Clone, Default)]
pub struct ClassInfo {
    /// Names of the connector components, in declaration order.
    pub ports: Vec<String>,
    /// Parameters with their default expressions, where declared.
    pub parameters: Vec<(String, Option<Expr>)>,
    /// The class description string.
    pub description: Option<String>,
    /// Whether the class can be instantiated as a component.
    pub instantiable: bool,
    /// What the class annotation said, as written: the drawing of its
    /// `Icon`, its `Documentation`, whatever else a tool reads.
    pub annotations: Vec<Expr>,
}

/// Summarize a class for tooling (the diagram editor).
pub fn class_info(classes: &[ClassDef], name: &str) -> Option<ClassInfo> {
    let registry: HashMap<&str, &ClassDef> = classes.iter().map(|c| (c.name.as_str(), c)).collect();
    let class = registry.get(name)?;
    let mut info = ClassInfo {
        description: class.description.clone(),
        annotations: class.annotations.clone(),
        instantiable: !class.partial && (class.kind.is_model() || class.kind == ClassKind::Record),
        ..ClassInfo::default()
    };
    collect_members(&registry, class, &mut info, 0);
    Some(info)
}

/// Walk a class and its bases, gathering ports and parameters.
fn collect_members(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    info: &mut ClassInfo,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let scope = class.name.as_str();
    for extend in &class.extends {
        if let Some(base) = lookup(registry, &extend.base, scope, &class.imports) {
            collect_members(registry, base, info, depth + 1);
        }
    }
    for component in &class.components {
        // `outer` declarations are references to an instance owned
        // elsewhere: they are neither ports nor parameters of this class.
        if component.scope == Scope::Outer {
            continue;
        }
        match component.variability {
            Variability::Parameter | Variability::Constant => info
                .parameters
                .push((component.name.clone(), component.binding.clone())),
            Variability::Continuous | Variability::Discrete => {
                let is_connector = lookup(registry, &component.type_name, scope, &class.imports)
                    .is_some_and(|c| c.kind == ClassKind::Connector);
                if is_connector {
                    info.ports.push(component.name.clone());
                }
            }
        }
    }
}

/// How many characters of a binding the note about a parameter carried
/// into the run shows.
const NOTE_BINDING_CHARS: usize = 120;

/// The binding of a parameter carried into the run, as the note shows it.
///
/// The start of the expression is what says which call or which name
/// stopped it; printed whole, one binding ran to a hundred kilobytes,
/// and a hundred and seven such notes came to 920 of the 1072 KB a
/// library check wrote. So the head is kept and the length is named,
/// which says how much was left out without printing it.
fn bound_to_note(binding: &Expr) -> String {
    let whole = format!("{binding:?}");
    let length = whole.chars().count();
    if length <= NOTE_BINDING_CHARS {
        return format!("it is bound to `{whole}`");
    }
    let head: String = whole.chars().take(NOTE_BINDING_CHARS).collect();
    format!("it is bound to `{head}...` ({length} characters in all)")
}

/// What an annotation said under a given name, where it said anything:
/// the string it carries, or an empty one where it is a bare word or
/// carries something else.
fn annotation_says(said: &[Expr], wanted: &str) -> Option<String> {
    said.iter().find_map(|entry| match entry {
        Expr::NamedArg(name, value) if name == wanted => Some(match value.as_ref() {
            Expr::Str(text) => text.clone(),
            _ => String::new(),
        }),
        Expr::Ref(name) if name == wanted => Some(String::new()),
        _ => None,
    })
}

/// Flatten the class named `top` into a flat model.
/// The classes the language defines itself.
///
/// `StateSelect` is the enumeration a model uses to say which
/// variables it would rather the compiler integrated. Its literals are
/// ordered from the least to the most insistent, which is the order
/// the specification gives them and the order a comparison reads.
fn built_in_classes() -> Vec<ClassDef> {
    vec![
        ClassDef {
            kind: ClassKind::Type,
            name: "StateSelect".to_string(),
            enumeration: ["never", "avoid", "default", "prefer", "always"]
                .iter()
                .map(|literal| literal.to_string())
                .collect(),
            ..ClassDef::empty()
        },
        // `ExternalObject` is the handle a library keeps outside
        // Modelica: a class extending it says how to make one and how
        // to let it go, both in another language. It holds nothing of
        // its own, so a component of such a class is no variables at
        // all - and what is done with the handle is done by calls this
        // compiler refuses where they are made.
        ClassDef {
            kind: ClassKind::Model,
            name: "ExternalObject".to_string(),
            partial: true,
            ..ClassDef::empty()
        },
    ]
}

/// Flatten a model and everything it holds into one system of
/// equations, with every name written out in full.
pub fn flatten(classes: &[ClassDef], top: &str) -> Result<Model, String> {
    // The types the language supplies rather than a library: they are
    // written as ordinary classes so that everything downstream reads
    // them the way it reads any other, and they are put in first so a
    // library that declares its own of that name wins.
    let built_in = built_in_classes();
    let made = constrained_packages::made_for(classes);
    let of_heirs = heirs_packages::made_for(classes);
    let registry: HashMap<&str, &ClassDef> = built_in
        .iter()
        .map(|c| (c.name.as_str(), c))
        .chain(classes.iter().map(|c| (c.name.as_str(), c)))
        .chain(of_heirs.iter().map(|c| (c.name.as_str(), c)))
        .chain(made.iter().map(|c| (c.name.as_str(), c)))
        .collect();
    // The registry stands for as long as this flattening lasts, so
    // what a name is found to mean in it is worth remembering: the
    // walk out of the enclosing packages is asked the same question
    // thousands of times over.
    let _standing = lookup::StandingNames::open();
    constants::TOP.with(|held| *held.borrow_mut() = top.to_string());
    impure::forget();
    // What one model's redeclarations wrote is that model's alone.
    // These tables are filled by the walk of one flattening and were
    // never emptied, so a pass over a library handed the next model on
    // the same thread whatever the last one left: `RoomCO2WithControls`
    // writes `DetailedPipeFlow(show_Res = true)`, and the
    // `TestJunctionIdeal` read after it on that thread grew nine
    // equations of Reynolds numbers it never asked for - 179 where it
    // counts 170 on its own. A count that depends on the company is
    // an instrument that lies about somebody.
    statements::forget_what_one_model_wrote();
    names::forget_standing();
    let top_class = registry
        .get(top)
        .ok_or_else(|| format!("unknown class `{top}`"))?;

    what_a_class_may_hold(classes, &registry)?;

    let mut acc = build_the_model(&registry, top_class)?;

    // An expandable connector holds whatever the connections to it
    // name, so its members exist only once every `connect` is in.
    expand_buses(&registry, &mut acc)?;

    // What the connections come to: the sets they draw, and the
    // equations those sets stand for.
    join_the_connections(&registry, &mut acc)?;

    // A constant minted for a medium is declared here, or the
    // equations stand on a name nothing says a word about.
    declare_the_minted_constants(&mut acc.components);

    let mut model = Model {
        transports: acc.transports.clone(),
        name: top_class.name.clone(),
        description: top_class.description.clone(),
        components: acc.components,
        equations: acc.equations,
        initial_equations: acc.initial_equations,
        asserts: acc.asserts,
        transitions: acc.transitions,
        initial_states: acc.initial_states,
        connection_graph: acc.connection_graph.clone(),
        when_clauses: acc.when_clauses,
        conditional: Vec::new(),
        experiment: top_class.experiment.clone(),
        functions: Vec::new(),
    };
    // An undecided `if` is counted with its branches in, so they join
    // the equations here and come off again further down.
    append_the_branches_for_counting(&mut model, &acc.conditional);
    // What the connections can still be asked, now that they are all
    // in: which ports are roots of the overconstrained graph, and how
    // many connections named each.
    let GraphAnswers {
        roots,
        rooted,
        connected,
    } = what_the_graph_answers(
        &acc.connection_graph,
        &acc.connects,
        &acc.roots,
        &acc.connect_rules,
        &model,
    )?;

    // A binding may name a parameter of a component built after it, so
    // the whole model is asked once more now that all of it exists.
    settle_what_the_neighbours_now_answer(&model, &mut acc.const_values);

    // The rounds above are the last word on what the compiler can work
    // out, so a parameter that asked to be settled and was not is news
    // here and nowhere later.
    note_the_evaluate_offers_declined(&model, &acc.const_values);

    fold_structural_ifs(&mut model, &acc.const_values);

    // Those answers put wherever the model asked the question.
    say_what_the_graph_answered(
        &mut model,
        &mut acc.conditional,
        &roots,
        &rooted,
        &connected,
    );

    // Clocked equations are lifted out before anything is checked:
    // what they leave behind is a `when` clause per clock, which the
    // rest of the pipeline already understands. The branches come off
    // first, and that order is the whole point: lifting the clocked
    // equations before them left a `when` per clock at the tail of the
    // list, and the truncation took equations the model still needed.
    take_the_counted_branches_off_again(&mut model, &acc.conditional);
    // An `if` decided on a tick never reached the partitions, and
    // where it says no more than one equation per name it can be
    // merged into one that they do read.
    merge_the_ifs_decided_on_a_tick(&mut model, &mut acc.conditional);
    partitions::partition_clocks(&mut model)?;
    // A draw of the impure generator is written out as the state it
    // reads and moves, now that every `when` it can stand in is here.
    impure::lower_draws(&mut model)?;
    crate::check::verify(&model)?;
    crate::check::whole_values_are_whole(&model, &acc.whole_given)?;
    crate::check::nothing_is_given_what_varies_more(&model, &constants::is_minted)?;
    // A mistake inside a branch the run may take is a mistake whether
    // or not the run takes it.
    check_the_model_with_its_branches(&model, &acc.conditional)?;
    // What the language supplies where a stream's flow is zero, put in
    // once the model as written has been checked as written.
    supply_the_stream_equations_at_zero_flow(&mut model.equations);
    // The branches themselves travel to the compiler, which settles
    // which one applies and compiles that mode as its own model.
    model.conditional = acc.conditional;
    // Strings are settled last, once every branch that could hold one
    // is in the model: what they leave behind is a Boolean where one
    // was compared, and nothing where one was declared.
    // A `size` written where the array had not been declared yet -
    // `extends SIMO(final nout = size(columns, 1))`, with `columns`
    // further down the same class - could not be settled there. Every
    // shape is in hand now, so it is settled here.
    settle_member_slices(&mut model, &acc.sizes);
    settle_sizes(&mut model, &acc.sizes);
    let settled = resolve_strings(&mut model)?;
    // A table the model wrote as a matrix is written out here, where
    // everything that could stand in it is settled - a file name is a
    // string, a smoothness a number - and what it leaves behind is
    // arithmetic with nothing outside Modelica left to run.
    tables::resolve_tables(&mut model, &acc.handles, &settled)?;
    restrictions::every_input_is_given_a_value(&acc.unsupplied, &model)?;
    external::nothing_left_unanswered(&model)?;
    // Whatever calls are still standing in the flat model are calls
    // nothing could inline. The bodies behind them travel with the
    // model, so the run can walk them for itself.
    carried::put_named_arguments_in_place(&mut model, &registry);
    model.functions = carried::programs_used(&model, &registry)?;
    enclosing_models::every_loose_reading_agrees()?;
    hand_out_package_starts(&mut model);
    report_the_size(&model);
    Ok(model)
}

/// Hold the equations gathered so far against [`MAX_NODES`], counting
/// only what is new since the last look.
///
/// Called along the way rather than at the end, because the end is a
/// door a wedged model never opens: a ceiling checked over a finished
/// pass stops nothing that runs away. The cursor is what makes "along
/// the way" affordable - an equation is measured once, when it first
/// appears, so the whole of flattening costs the number of nodes it
/// produced, however often the check is made.
///
/// The refusal names the model and the count that broke the ceiling,
/// because a model that grew past a bound and a model that was stopped
/// for some other reason look the same from outside otherwise.
fn hold_the_size(acc: &mut Flat, class: &str) -> Result<(), String> {
    let ceiling = match std::env::var("OXIDELICA_MAX_NODES") {
        Ok(asked) => asked.parse().unwrap_or(MAX_NODES),
        Err(_) => MAX_NODES,
    };
    for equation in &acc.equations[acc.counted_up_to..] {
        let mut here = 0usize;
        equation.lhs.for_each(&mut |_| here += 1);
        equation.rhs.for_each(&mut |_| here += 1);
        acc.nodes_so_far += here;
    }
    acc.counted_up_to = acc.equations.len();
    if acc.nodes_so_far > ceiling {
        return Err(format!(
            "flattening `{class}` grew past {ceiling} nodes of equations \
             ({} so far, over {} equations); the model is either far larger \
             than any of the standard library or something is expanding \
             without end",
            acc.nodes_so_far,
            acc.equations.len(),
        ));
    }
    Ok(())
}

/// How big the flat model came out, behind `OXIDELICA_SIZE_PROBE=1`.
///
/// Flattening has no ceiling over volume. `MAX_DEPTH` and
/// `MAX_WHILE_ROUNDS` guard recursion and a loop, and the time ceiling
/// is checked against the totals of a finished pass - which is a door
/// a wedged model never opens. What a ceiling would count is nodes,
/// because nodes are what the compiler already holds and what actually
/// grew, where time is not reproducible across two machines and a
/// count of substitutions says nothing about the size of each.
///
/// This is the measurement the number would be chosen from, and only
/// that: it prints, it does not refuse. The equation list only ever
/// grows during flattening, so its final size is also its peak, and
/// counting once at the end says the same thing as an accumulator
/// threaded through twenty-one places that push to it.
/// The starts the packages gave their types, handed out now that the
/// whole model is in and it can be said who has an equation of its own.
///
/// A medium's type start says where an unknown of that type is to be
/// looked for when nothing else says so - which is the case of a state
/// and of the unknown a loop iterates on. A variable the model defines
/// outright, `x = expr` with `x` on the left and nowhere on the right,
/// is a different case: its equation says what it is, and a start
/// written for the whole type may stand on another branch of the
/// properties entirely. `h_v = dewEnthalpy(sat)` in the drum boiler is
/// a vapour enthalpy near 2.7e6, the type's start is the liquid
/// `1e5`, and handed that start the initialization went to another
/// root and never left the first instant. A declaration's own binding
/// on a variable is the same equation and has become one by now.
fn hand_out_package_starts(model: &mut Model) {
    if !model
        .components
        .iter()
        .any(|component| component.start_given_by_package.is_some())
    {
        return;
    }
    let defined: HashSet<&str> = model
        .equations
        .iter()
        .filter_map(|equation| match &equation.lhs {
            Expr::Ref(name) if !mentions_ref(&equation.rhs, name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let defined: HashSet<String> = match std::env::var("OXIDELICA_TYPE_START_TO_DEFINED").as_deref()
    {
        Ok("1") => HashSet::new(),
        _ => defined.into_iter().map(str::to_string).collect(),
    };
    for component in &mut model.components {
        let Some(value) = component.start_given_by_package.take() else {
            continue;
        };
        // What the type said for itself, where it said a number,
        // stands: the package's word is taken only where the type's
        // own start was a name it could not settle, or where there was
        // none. `MomentumBalanceFittings` showed why - its ports keep
        // the `1e5` of the type, and handing `5e6` to the unknowns
        // beside them that nothing defines put one loop's starts on
        // two different pressures, and the Newton direction stalled.
        // A start the model wrote outranks both, and a parameter's
        // start is no place a run begins from.
        let open = (component.start.is_none()
            || (component.start_from_type && !matches!(component.start, Some(Expr::Number(_)))))
            && component.variability == Variability::Continuous;
        if open && !defined.contains(&component.name) {
            component.start = Some(value);
            component.start_from_type = true;
        }
    }
}

fn report_the_size(model: &Model) {
    if std::env::var_os("OXIDELICA_SIZE_PROBE").is_none() {
        return;
    }
    let count = |expr: &Expr| {
        let mut nodes = 0usize;
        expr.for_each(&mut |_| nodes += 1);
        nodes
    };
    let mut in_equations = 0usize;
    let mut largest = (0usize, String::new());
    for equation in model.equations.iter().chain(&model.initial_equations) {
        let here = count(&equation.lhs) + count(&equation.rhs);
        in_equations += here;
        if here > largest.0 {
            largest = (here, format!("{:?} = {:?}", equation.lhs, equation.rhs));
        }
    }
    let mut in_bindings = 0usize;
    for component in &model.components {
        if let Some(binding) = component.binding.as_ref() {
            in_bindings += count(binding);
        }
    }
    // The two halves apart, because a ceiling over the wrong one is no
    // ceiling at all - and the largest single equation beside them,
    // since a model may be big by having many or by having one giant.
    eprintln!(
        "size-probe: {}\tnodes {}\tequations {} in {}\tbindings {}\tcomponents {}\tlargest {} [{}]",
        model.name,
        in_equations + in_bindings,
        in_equations,
        model.equations.len() + model.initial_equations.len(),
        in_bindings,
        model.components.len(),
        largest.0,
        largest.1.chars().take(120).collect::<String>(),
    );
}

/// What the language asks of a class however it is used, checked over
/// the classes rather than the instances so that a `partial` one
/// others are built on is checked too.
///
/// Moved out of `flatten` unchanged.
fn what_a_class_may_hold(
    classes: &[ClassDef],
    registry: &HashMap<&str, &ClassDef>,
) -> Result<(), String> {
    // A package holds classes and constants and nothing else: the
    // specification forbids a parameter or a variable in one, since a
    // package has no instance for a value to belong to.
    for class in classes.iter().filter(|c| c.kind == ClassKind::Package) {
        if let Some(loose) = class
            .components
            .iter()
            .find(|c| !matches!(c.variability, Variability::Constant))
        {
            return Err(format!(
                "`{}.{}` is a {} in a package; a package may hold only classes and constants",
                class.name,
                loose.name,
                match loose.variability {
                    Variability::Parameter => "parameter",
                    Variability::Discrete => "discrete variable",
                    _ => "variable",
                }
            ));
        }
    }

    restrictions::no_package_extends_a_replaceable(classes, registry)?;

    if !restrictions::assignments_unheld() {
        for class in classes {
            restrictions::only_what_may_be_assigned_is(registry, class)?;
        }
    }

    // A `block` is a model whose connectors all have a direction.
    for class in classes.iter().filter(|c| c.kind == ClassKind::Block) {
        restrictions::every_connector_of_a_block_is_causal(registry, class)?;
        restrictions::every_output_of_a_block_is_settled_inside(registry, class)?;
    }
    Ok(())
}

/// The whole model built from the top class down, twice where it has
/// to be.
///
/// `Connections.isRoot(frame_a.R)` is a question about the model as a
/// whole: a class asking it cannot be built until the graph is drawn,
/// and the graph is drawn from what building gathers. So the first
/// pass sets those `if` equations aside and is kept only for its
/// graph, and everything is built again with the answers in hand.
///
/// Moved out of `flatten` unchanged.
fn build_the_model(
    registry: &HashMap<&str, &ClassDef>,
    top_class: &ClassDef,
) -> Result<Flat, String> {
    // A helper class checked on its own has nothing above it to hold
    // the shared instances its parts reach up to, and every `outer`
    // in it would go unanswered. The language says to declare the
    // missing `inner` at the top of the model with its own defaults
    // and say so (MLS 5.4), which is what every other tool does.
    let minted = mint_the_missing_inners(registry, top_class);
    let top_owned;
    let top_class = match minted.is_empty() {
        true => top_class,
        false => {
            let mut grown = top_class.clone();
            for (name, class) in &minted {
                eprintln!(
                    "note: `outer {class} {name}` in `{}` has no `inner` declaration above it; \
                     one is declared at the top of the model with the class's own defaults",
                    top_class.name
                );
                let mut held = machines::blank_component();
                held.name = name.clone();
                held.type_name = class.clone();
                held.scope = Scope::Inner;
                grown.components.push(held);
            }
            top_owned = grown;
            &top_owned
        }
    };
    let mut acc = Flat::default();
    let env = Env {
        outer_sizes: &HashMap::new(),
        sizing_shapes: &HashMap::new(),
        overrides: &[],
        redeclares: &[],
        inners: &HashMap::new(),
        broken: &[],
        handed_shapes: &HashMap::new(),
        inside_a_parameter: false,
    };
    // A model written inside a package that extends a medium - the
    // examples of `Media.Examples.TwoPhaseWater` extend `StandardWater`
    // and then declare their own models beside it - reads the medium's
    // constants under that package, the way a component typed
    // `Medium.BaseProperties` reads them under `Medium`.
    let _asked = inlining::AskedAs::enclosing_package(top_class, registry);
    instantiate(registry, top_class, "", &env, &mut acc, 0)?;

    // `Connections.isRoot(frame_a.R)` is a question about the model as
    // a whole: a multibody body has states when nothing else settles
    // its orientation, and which body that is comes out of the graph
    // the connections draw. A class asking it cannot be built until
    // the graph is drawn, and the graph is drawn from what building
    // gathers - so the first pass sets those `if` equations aside and
    // is kept only for its graph, and everything is built again with
    // the answers in hand.
    if acc.graph_asked {
        let roots = choose_roots(&acc.connection_graph, &acc.connects)?;
        let rooted = connections::rooted_map(&acc.connection_graph, &acc.connects, &roots);
        let counts = tally(&acc.connects);
        acc = Flat {
            roots,
            rooted,
            counts,
            answered: true,
            ..Flat::default()
        };
        instantiate(registry, top_class, "", &env, &mut acc, 0)?;
    }

    Ok(acc)
}

/// The `inner` declarations a top class is missing, name and class.
///
/// Empty for a model that holds everything its parts reach up to,
/// which is nearly every model of a library; the walk only happens
/// where an `outer` went unanswered, so the usual case pays one
/// traversal and mints nothing.
fn mint_the_missing_inners(
    registry: &HashMap<&str, &ClassDef>,
    top_class: &ClassDef,
) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    outers_with_no_inner(
        registry,
        top_class,
        &HashMap::new(),
        &mut missing,
        &mut seen,
        0,
    );
    missing
}

/// Whether a connector is a port of the model being flattened, rather
/// than a port of one of its components.
///
/// A port of the top model has no level above it to be joined from, so
/// its outside half stands as a set of one and the flow through it is
/// zero. That was read off the path: a name with no dot in it. But a
/// port may hold ports - the thermal bus of the machine libraries
/// carries a heat port per winding beside its scalar ones - and
/// `bus.winding[1]` is as much a port of the top model as `bus` is,
/// while `component.pin` is not. What decides it is the head of the
/// path: the thing the port hangs off. Where that head is itself a
/// connector of the model, everything below it stands where it stands;
/// where the head is a component, the port belongs to that component
/// and the level above is real.
///
/// Read off the dot alone, a bus member was left carrying a flow no
/// equation named, and the induction machines of `FundamentalWave`
/// were refused as unbalanced by exactly the number of members their
/// thermal port holds.
fn is_a_port_of_the_top(connectors: &HashMap<String, String>, path: &str) -> bool {
    match path.split_once('.') {
        None => true,
        Some((head, _)) => connectors.contains_key(head),
    }
}

/// What every connection set is read against and never writes: the
/// registry, the nodes of the overconstrained graph, and the three
/// answers the phases before the walk worked out. All of it stands
/// before the first set is walked and none of it moves while they are.
///
/// A bundle for the reason `StreamContext` is one: the walk of a set is
/// a function of its own, and five lookups handed over one at a time
/// say no more than one name for what they are together does.
struct SetContext<'a> {
    /// Class definitions: the members a connector holds, and the
    /// equality constraint of a record.
    registry: &'a HashMap<&'a str, &'a ClassDef>,
    /// Every node of the overconstrained graph, branches and roots
    /// alike: a ground declares its reference a root and ties nothing
    /// to it, and a member of that record is still an edge rather than
    /// an equality.
    graph_nodes: HashSet<&'a str>,
    /// Which connectors no `connect` names anywhere. A set of one is
    /// not the same thing: a port joined from inside its own class and
    /// left alone by the level above stands as a set of one too, and
    /// what it is short of is the seam rather than a value.
    never_joined: HashSet<String>,
    /// What the model states outright, by name on the left of an
    /// equation. A name that already has a definition must not be
    /// given a second one.
    stated_outright: HashSet<String>,
    /// The set each connector stands in as an inside connector, which
    /// is its parent's: what an outside port hears from above, for the
    /// equation of 15.2.
    parent_set: HashMap<String, Vec<(String, bool)>>,
}

impl SetContext<'_> {
    /// Whether a name is a node of the overconstrained graph, where a
    /// connection is an edge rather than an equality.
    fn in_the_graph(&self, node: &str) -> bool {
        self.graph_nodes.contains(node)
    }
}

/// The forest drawn over the parts of the overconstrained graph as the
/// sets are walked. One graph spans every set - a plug's angle travels
/// through the connections of the whole model - so what has already
/// been tied together carries from one set to the next, and a tree kept
/// per set would call the second ring of a model a first.
///
/// A forest and not a tree: a connection joining two parts that each
/// hold a declared root is the breakable edge, the same edge
/// `choose_roots` breaks, and breaking it is what leaves every tree
/// with one root.
///
/// The four tables were four locals of `join_the_connections` threaded
/// by hand through two closures, which is what a type says better: they
/// are one thing with one lifetime, the whole walk.
struct SpanningForest {
    /// The parts the written branches tie together, which is what tells
    /// a loop-closing connection from an ordinary one. Drawn once: it
    /// is the same graph for every set.
    branch_parts: HashMap<String, usize>,
    /// Parts minted for graph nodes no branch names, kept across the
    /// sets: a ground's reference must be the same part wherever it is
    /// met, or the tree loses track of what it has already tied.
    lone: HashMap<String, usize>,
    /// The next part to mint.
    next_part: usize,
    /// Which part each part hangs under, with the path to the root
    /// compressed as it is walked.
    tied: HashMap<usize, usize>,
    /// The parts holding a declared root. A connection joining two of
    /// them writes no equality: each root states its own reference.
    rooted_parts: HashSet<usize>,
}

impl SpanningForest {
    /// Drawn over one model's graph, with the part of every declared
    /// root marked. `OXIDELICA_JOIN_ROOTS` leaves them unmarked, which
    /// is the older reading that joins two roots with an equality.
    fn drawn_over(graph: &[GraphClause]) -> Self {
        let branch_parts = connections::branch_parts(graph);
        let mut forest = Self {
            next_part: branch_parts.values().copied().max().map_or(0, |n| n + 1),
            branch_parts,
            lone: HashMap::new(),
            tied: HashMap::new(),
            rooted_parts: HashSet::new(),
        };
        let join_roots = std::env::var_os("OXIDELICA_JOIN_ROOTS").is_some();
        for clause in graph.iter().filter(|_| !join_roots) {
            if let GraphClause::Root(node) = clause {
                let part = forest.part_of(node.clone());
                forest.rooted_parts.insert(part);
            }
        }
        forest
    }

    /// The part a graph node stands in, minting one where no branch
    /// names it. A node no branch names is a part of its own rather
    /// than absent: left out, the set it stands in draws no tree at all
    /// and writes every equality it has.
    fn part_of(&mut self, node: String) -> usize {
        match self.branch_parts.get(&node) {
            Some(part) => *part,
            None => {
                let next = &mut self.next_part;
                *self.lone.entry(node).or_insert_with(|| {
                    let part = *next;
                    *next += 1;
                    part
                })
            }
        }
    }

    /// The root of the tree a part hangs in, compressing the path to it
    /// on the way.
    fn root_of(&mut self, part: usize) -> usize {
        match self.tied.get(&part).copied() {
            Some(up) if up != part => {
                let found = self.root_of(up);
                self.tied.insert(part, found);
                found
            }
            _ => part,
        }
    }

    /// Whether a part holds a declared root.
    fn is_rooted(&self, part: usize) -> bool {
        self.rooted_parts.contains(&part)
    }

    /// Hang one root under another, carrying a declared root up with
    /// it: the tree that results still holds the root it held.
    fn tie(&mut self, under: usize, over: usize) {
        self.tied.insert(under, over);
        if self.rooted_parts.contains(&under) {
            self.rooted_parts.insert(over);
        }
    }
}

/// What every `connect` of the model comes to.
///
/// The connectors joined by connections fall into sets, and a set is
/// what the equations are written about: the potentials across it are
/// equal and the flows into it sum to nothing. Stream variables are
/// answered from the same sets, since `inStream` is a question about
/// one.
///
/// Moved out of `flatten` unchanged.
fn join_the_connections(registry: &HashMap<&str, &ClassDef>, acc: &mut Flat) -> Result<(), String> {
    // Connection sets via union-find over connector instance paths.
    // The paths are put in order first: what a hash map hands back
    // comes out differently in every process, and everything below
    // here - which connector a set is named after, which equation is
    // written first, and so which one the index reduction finds left
    // over - would come out differently with it.
    let inside = the_ports_inside_ports(&acc.connectors);
    let joined = the_connects_cut_open(registry, acc, &inside);
    // A member of a connection set is a connector together with the
    // side of the class boundary it is joined from, not a path. The
    // port of a submodel is one thing in the `connect` its parent
    // writes and another in the `connect` its own class writes, and a
    // set keyed by the path alone grows through the boundary and
    // joins the two into a single sum. What that costs is exactly one
    // equation for every port connected on both sides: the flow
    // through the boundary, which nothing else writes.
    // A connector stands in the sets on the sides it is actually
    // joined from, and only those. A port joined from both is two
    // members of two sets - that is the whole of this - but a port
    // joined from one side has one member, and giving it the other as
    // well would leave a half-set of one, which is read as unconnected
    // and given a second equation for the flow the first set already
    // sums.
    let mut paths = the_connectors_the_joins_name(acc, &joined);
    let mut alone = the_connectors_no_join_names(acc, &paths);
    // Which connectors no `connect` names anywhere. A set of one is
    // not the same thing: a port joined from inside its own class and
    // left alone by the level above stands as a set of one too, and
    // what it is short of is the seam rather than a value. An `input`
    // is given its start below, and only for a connector of the first
    // kind - giving one to the second writes over what the class
    // inside already states, and the model comes out with more
    // equations than unknowns.
    let never_joined: HashSet<String> = alone.iter().map(|(path, _)| path.clone()).collect();
    let sides = the_sides_each_is_joined_from(&paths);
    let flow_members = the_members_that_carry_flow(registry, acc);
    let spoken_for = the_ports_the_model_speaks_for(acc, &flow_members);
    let half_seams = the_submodel_ports_the_level_above_left(&sides, &spoken_for);
    let by_hand = the_ports_a_definition_silences(acc);
    let top_seams = the_top_ports_with_no_level_above(registry, acc, &sides, &by_hand);
    alone.extend(top_seams);
    alone.extend(half_seams);
    alone.sort();
    alone.dedup();
    paths.extend(alone);
    paths.sort();
    paths.dedup();
    let mut sets = the_connection_sets(&paths, &joined)?;
    if std::env::var_os("OXIDELICA_RING_PROBE").is_some() {
        for clause in &acc.connection_graph {
            match clause {
                GraphClause::Branch(a, b) => eprintln!("ring branch: {a} -- {b}"),
                GraphClause::Root(a) => eprintln!("ring root: {a}"),
                GraphClause::PotentialRoot(a, p) => eprintln!("ring proot: {a} ({p})"),
            }
        }
    }
    // The forest over the parts of that graph, which is what every set
    // after the first is tied into.
    let mut forest = SpanningForest::drawn_over(&acc.connection_graph);
    let known = SetContext {
        registry,
        graph_nodes: acc
            .connection_graph
            .iter()
            .flat_map(|clause| match clause {
                GraphClause::Root(node) | GraphClause::PotentialRoot(node, _) => {
                    vec![node.as_str()]
                }
                GraphClause::Branch(a, b) => vec![a.as_str(), b.as_str()],
            })
            .collect(),
        never_joined,
        stated_outright: what_the_model_states_outright(registry, acc),
        // The set each connector stands in as an inside connector,
        // which is its parent's: what an outside port hears from
        // above, for the equation of 15.2 below.
        parent_set: the_parent_sets(&sets),
    };
    for members in sets.iter_mut() {
        let class_name = acc.connectors[members[0].0].clone();
        let class = registry[class_name.as_str()];
        let held = connector_members(registry, class);
        the_set_members_agree_in_shape(registry, acc, members, &class_name, class)?;
        the_stream_connector_has_one_flow(&held, &class_name)?;
        // A connector that is one value rather than a set of members -
        // `connector RealInput = input Real` - joins on itself: there
        // is no member to name, so the paths are the variables.
        if held.is_empty() && class.alias_of.is_some() {
            let added = the_equations_of_an_alias_set(
                registry,
                acc,
                members,
                &class_name,
                class,
                &known.never_joined,
                &known.stated_outright,
            );
            acc.equations.extend(added);
            continue;
        }
        for member_component in &held {
            let added = the_equations_of_a_member(
                &known,
                acc,
                &mut forest,
                members,
                class,
                &held,
                member_component,
            );
            acc.equations.extend(added);
        }
    }

    // `inStream` and `actualStream` are functions of the connection
    // set, so only now, with the sets known, do they have a value.
    //
    // The streams come last, and they are a phase of their own below:
    // what a port hears is what stands in the node with it, so every
    // set has to be whole before a single `inStream` can be answered.
    resolve_the_streams(registry, &sets, acc)?;

    // The branches of a run-time `if` are checked one equation at a
    // time, the way they were written: merged into residuals they
    // would look like a volt equated to an ampere, which is exactly
    // what an ideal switch is and not a mistake.

    Ok(())
}

/// The name one member of a connector goes by in the flat model: the
/// path of the connector the set joined, and the member under it.
///
/// Three readings build this name - the test that a member is owed no
/// equation, the equations a member is worth over a set, and the node
/// of the overconstrained graph a member stands in - and anything that
/// survives flattening carries the flat model's names rather than the
/// names of the class that wrote it. A name built three ways is three
/// spellings of one fact.
fn the_member_of(path: &str, member: &str) -> String {
    format!("{path}.{member}")
}

/// What every member of a set beyond the first is equated to the first
/// by - and, where the set belongs to the overconstrained graph of 9.4,
/// which of those equalities the spanning tree leaves unwritten.
///
/// The two readings are one phase and not two. Outside the graph every
/// pair is an equality and the tree never refuses one; inside it a
/// connection is an edge, the branches the components wrote are already
/// drawn, and a pair whose two sides a branch ties together closes a
/// loop. A loop-closing connection owes the record's
/// `equalityConstraint`, which for the reference angle is a residue of
/// no elements - no equation at all. Written as two phases, the walk
/// would have to be made twice, and the tree only means anything
/// against the order the equalities are written in.
fn the_potential_equalities(
    known: &SetContext,
    forest: &mut SpanningForest,
    members: &[(&str, bool)],
    class: &ClassDef,
    member: &str,
) -> Vec<EquationItem> {
    let mut added = Vec::new();
    let var = |path: &str| the_member_of(path, member);
    // A node of the graph that no branch names - a ground
    // declaring the reference and tying nothing to it - is
    // a part on its own rather than absent: left out, the
    // set it stands in draws no tree at all and writes
    // every equality it has.
    let node_of = |path: &str, forest: &mut SpanningForest| {
        let node = the_node_a_member_stands_in(known, path, member)?;
        Some(forest.part_of(node))
    };
    // Every member of a set is joined to every other,
    // so the set is walked in order and each in-graph
    // member is tied to the tree the ones before it built.
    // A member whose part is tied there already is the one
    // that closes the loop, and its equality is what the
    // record's `equalityConstraint` replaces - a residue of
    // no elements, for the reference angle.
    // And only where the record's constraint is empty:
    // three residues of a multibody orientation are three
    // equations this compiler does not write yet, and
    // dropping the equalities there takes equations away
    // and puts none back.
    let empty_constraint = connections::constraint_is_empty(known.registry, class, member);
    let carries = |path: &str, forest: &mut SpanningForest, tree: &mut Option<usize>| {
        if !empty_constraint {
            return true;
        }
        let Some(part) = node_of(path, forest) else {
            return true;
        };
        match *tree {
            None => {
                *tree = Some(part);
                true
            }
            Some(so_far) => {
                let (ra, rb) = (forest.root_of(so_far), forest.root_of(part));
                if ra == rb {
                    return false;
                }
                if forest.is_rooted(ra) && forest.is_rooted(rb) {
                    return false;
                }
                forest.tie(ra, rb);
                true
            }
        }
    };
    let mut tree = None;
    carries(members[0].0, forest, &mut tree);
    for (other, _) in &members[1..] {
        if !carries(other, forest, &mut tree) {
            say_what_the_tree_decided(known, member, other, members[0].0, false);
            continue;
        }
        added.push(EquationItem {
            lhs: Expr::Ref(var(other)),
            rhs: Expr::Ref(var(members[0].0)),
            origin: String::new(),
        });
        say_what_the_tree_decided(known, member, other, members[0].0, true);
    }
    added
}

/// What `OXIDELICA_RING_PROBE=1` says the spanning tree of 9.4 decided
/// about one potential equality of a connection set: which pair of
/// connectors, which member, and - where the equality was dropped -
/// which graph node each side was read as.
///
/// A count of dropped equalities says a model is short of some; the
/// names say which ring the compiler thought it had already closed,
/// which is the question a model refused as over-determined raises.
///
/// The verdict is what the probe reports rather than a switch over what
/// it does: both halves name the same pair, and only the dropped one
/// has nodes to show for itself.
fn say_what_the_tree_decided(
    known: &SetContext,
    member: &str,
    other: &str,
    first: &str,
    kept: bool,
) {
    if std::env::var_os("OXIDELICA_RING_PROBE").is_none() {
        return;
    }
    let whole = |path: &str| the_member_of(path, member);
    if kept {
        eprintln!("ring keep: {} = {}", whole(other), whole(first));
        return;
    }
    let node = |path: &str| the_node_a_member_stands_in(known, path, member).unwrap_or_default();
    eprintln!(
        "ring drop: {} = {} [member {}] nodes {} / {}",
        whole(other),
        whole(first),
        member,
        node(other),
        node(first),
    );
}

/// Whether a member of a connector is owed no equation at all, whatever
/// the set it stands in holds.
///
/// Three readings, each of them a case where writing the equation gives
/// a wrong answer rather than a redundant one, and the first two of
/// them are about a name the flat model does not carry. A member that
/// is a connector in its own right has its equations written where that
/// connector is joined; a member the model carries under no name at all
/// has nothing to equate; and a parameter is settled before the run
/// begins, so equating it asks the run to solve for a constant.
///
/// Asked as one question because the answer is one: this member
/// contributes nothing here. Asked as three guards inside the walk,
/// they read as the first three of seven cases rather than as the gate
/// before any of them.
fn no_equation_is_owed(acc: &Flat, members: &[(&str, bool)], member_component: &Component) -> bool {
    let var = |path: &str| the_member_of(path, &member_component.name);
    // A member that is a connector in its own right is joined
    // as a set of its own - the pins of a plug are joined pin
    // to pin - and its equations are written there. Writing
    // them here as well would state every one of them twice.
    // A plug holds `pin[m]`, so the member is found as an
    // element and never under the bare name: asking only for
    // the name itself would write equations about a `pin` no
    // component of the flat model is called.
    let is_a_connector = |path: &str| {
        let whole = var(path);
        acc.connectors.contains_key(&whole)
            || acc
                .connectors
                .keys()
                .any(|known| known.starts_with(&format!("{whole}[")))
    };
    if members.iter().any(|(path, _)| is_a_connector(path)) {
        return true;
    }
    // A member that is a zero-length array is no variable at
    // all: a fluid port carries `Xi[nXi]`, the independent mass
    // fractions, and a single-substance medium has `nXi = 0`,
    // so the port has no `Xi` to equate. Left in, the potential
    // equality names `port.Xi` on both sides, which no
    // component of the flat model is called, and the whole
    // model is refused for a connection that says nothing. So a
    // member the flat model does not carry - as a scalar or as
    // any element - contributes no equation, the same way an
    // unconnected flow of one skips a name it has not got.
    let carried = |path: &str| {
        let whole = var(path);
        acc.components
            .iter()
            .any(|c| c.name == whole || c.name.starts_with(&format!("{whole}[")))
            || acc.connectors.contains_key(&whole)
    };
    if !members.iter().any(|(path, _)| carried(path)) {
        return true;
    }
    // A parameter of a connector is not a variable the
    // connection solves for: the fluid ports of the heat-flow
    // library each carry the medium they are filled with, and
    // joining two of them says the media must agree, not that
    // one is computed from the other. Equating them would ask
    // the run to solve for something settled before it began.
    matches!(
        member_component.variability,
        Variability::Parameter | Variability::Constant
    )
}

/// Every equation one member of a connector is worth over one
/// connection set: the potential equalities, the Kirchhoff sum of a
/// flow, the mix of a stream, and the start an unconnected `input` is
/// owed.
///
/// Moved out of `join_the_connections`. The lines are the lines that
/// were there, eight spaces to the left, with two differences that the
/// borrow checker asks for and the answers are checked against: the
/// equations are returned rather than pushed into the accumulator - the
/// walk holds a borrow of one of its fields - and the `continue`s that
/// ended this member's turn are returns, three of them now inside the
/// test above that says no equation is owed at all.
fn the_equations_of_a_member(
    known: &SetContext,
    acc: &Flat,
    forest: &mut SpanningForest,
    members: &[(&str, bool)],
    class: &ClassDef,
    held: &[Component],
    member_component: &Component,
) -> Vec<EquationItem> {
    let mut added = Vec::new();
    let var = |path: &str| the_member_of(path, &member_component.name);
    if no_equation_is_owed(acc, members, member_component) {
        return added;
    }
    if member_component.stream {
        // An inside connector's outflow is set by its own
        // component, and `inStream` reads the others' below.
        // An outside one's is written by nobody inside its
        // class, so the connection owes it the mix of 15.2.
        let flow_name = held.iter().find(|c| c.flow).map(|c| c.name.clone());
        // An array member is carried element by element, so
        // the equation is written once per element.
        if let (true, Some(flow_name)) = (connections::outside_stream_open(), flow_name) {
            let elements =
                connections::stream_elements(members, &member_component.name, &acc.components);
            for element in &elements {
                added.extend(connections::outside_stream_equations(
                    members,
                    &member_component.name,
                    &flow_name,
                    element,
                    &known.parent_set,
                ));
            }
        }
        return added;
    }
    if member_component.flow {
        if members.len() == 1 {
            // Unconnected connector: flow forced to zero.
            added.push(EquationItem {
                lhs: Expr::Ref(var(members[0].0)),
                rhs: Expr::Number(0.0),
                origin: String::new(),
            });
        } else {
            // Kirchhoff sum over the set, with the two sides
            // of the boundary against each other. What flows
            // into a set from inside leaves it on the outside,
            // and the convention - inside positive into the
            // node, outside negative - is the one the stream
            // weights already keep.
            let sum = members
                .iter()
                .map(|(path, outside)| match outside {
                    false => Expr::Ref(var(path)),
                    true => Expr::Neg(std::sync::Arc::new(Expr::Ref(var(path)))),
                })
                .reduce(|a, b| {
                    Expr::Bin(BinOp::Add, std::sync::Arc::new(a), std::sync::Arc::new(b))
                })
                .expect("non-empty set");
            added.push(EquationItem {
                lhs: sum,
                rhs: Expr::Number(0.0),
                origin: String::new(),
            });
        }
    } else if members.len() == 1
        && member_component.causality == Causality::Input
        && known.never_joined.contains(members[0].0)
        && !known.stated_outright.contains(&var(members[0].0))
    {
        // An `input` nothing is joined to is supplied from
        // outside the model, exactly as an unconnected `flow`
        // carries nothing: the set of one says nobody inside
        // writes it. The environment of this run writes
        // nothing either, so what it stands at is its own
        // declared start - the same reading a function gives
        // an argument the caller left out.
        //
        // Without this the name is an unknown no equation
        // determines, and the model is refused as unbalanced
        // for a value that was never the model's to find.
        let whole = var(members[0].0);
        let value = the_value_it_stands_at(acc, &whole);
        added.push(EquationItem {
            lhs: Expr::Ref(whole),
            rhs: value,
            origin: String::new(),
        });
    } else if members.len() > 1 {
        added.extend(the_potential_equalities(
            known,
            forest,
            members,
            class,
            &member_component.name,
        ));
    }
    added
}

/// Whether a name states the set it stands in: its own connector is
/// declared an `output`, so a value travels out of it.
///
/// Which way a name is causal is asked of the name's own connector and
/// never of the set's. A set joins an output to an input, so one class
/// is picked to describe the whole set and it answers for the other
/// member as well: asked of the set, the `y` of a block whose `u` is a
/// signal was read as an input and given a value of its own on top of
/// the one the model computes.
fn states_the_set(registry: &HashMap<&str, &ClassDef>, acc: &Flat, path: &str) -> bool {
    acc.connectors
        .get(path)
        .and_then(|of| registry.get(of.as_str()))
        .is_some_and(|of| of.alias_causality == Causality::Output)
}

/// Whether a name is a value handed down from above: an `input` of the
/// model itself, which seen from inside the model is a source.
///
/// Everything the model wired it to takes its value from there. Read
/// the other way round the equality points inward, the top-level name
/// is left with nothing writing it, and the model is refused as
/// unbalanced - which is what a block asked for on its own rather than
/// as a component of an example did.
///
/// Only a name of the top level qualifies, which is a name with no dot
/// in it. The same connector one layer down is a port of a component,
/// and the class above owes it a value.
fn handed_down_from_above(registry: &HashMap<&str, &ClassDef>, acc: &Flat, path: &str) -> bool {
    !path.contains('.')
        && acc
            .connectors
            .get(path)
            .and_then(|of| registry.get(of.as_str()))
            .is_some_and(|of| of.alias_causality == Causality::Input)
}

/// Which member of an alias set the others take their value from.
///
/// Not the one the set happened to begin with. An `input` takes its
/// value from whatever it was connected to and an `output` states one,
/// so writing the equality the other way round gives a signal that
/// already had a definition a second one and leaves the input with
/// none - on a clocked signal, a model refused as unbalanced.
///
/// Three readings in order, and the order is what two repairs are made
/// of. An `output` of a component inside comes first: a set holding one
/// is already told what to carry, and a top-level input joined to it is
/// reading a source's signal through the model's own port rather than
/// supplying it. Then a value handed down from above. The model's own
/// `output` comes last of the three, for the reason written against the
/// switch below.
fn the_source_of_an_alias_set<'m, 'p>(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
    members: &'m [(&'p str, bool)],
) -> &'m (&'p str, bool) {
    // An `output` of the model itself is not a source either.
    // Seen from inside it is where a value is handed out, and
    // nothing writes it unless something inside the set does.
    // Taken as the source of a set that also holds a top-level
    // `input`, the input was equated to it and nothing gave
    // either of them a value: a generic adder wiring its `a[i]`
    // straight on to its `s[i]` was refused as one equation
    // short. So the outputs of components come first, then a
    // value handed down, and only then the model's own output.
    let own_output_last = std::env::var_os("OXIDELICA_TOP_OUTPUT_AS_SOURCE").is_none();
    let inner_output = |path: &str| {
        states_the_set(registry, acc, path) && (!own_output_last || path.contains('.'))
    };
    members
        .iter()
        .find(|(path, _)| inner_output(path))
        .or_else(|| {
            members
                .iter()
                .find(|(path, _)| handed_down_from_above(registry, acc, path))
        })
        .or_else(|| {
            members
                .iter()
                .find(|(path, _)| states_the_set(registry, acc, path))
        })
        .unwrap_or(&members[0])
}

/// One set of a connector that is one value rather than a set of
/// members - `connector RealInput = input Real` - joined on itself:
/// there is no member to name, so the paths are the variables.
///
/// Moved out of `join_the_connections`. The lines are the lines that
/// were there, eight spaces to the left of where they stood, and the
/// two `continue`s of the loop they sat in are a return instead: the
/// case always ended that loop's turn, which is what lets it be a
/// function at all.
///
/// What is not a pure move is that the equations are returned rather
/// than pushed. Inside the loop they went straight into the
/// accumulator, which a function cannot do here: the walk of the sets
/// holds a borrow of one of the accumulator's own fields - the
/// overconstrained graph - and that is a thing the compiler allows
/// inside one body and not across a call. Handing the equations back
/// keeps every borrow here a shared one. The order they reach the model
/// in is the order they were pushed in, which is what the answers are
/// checked by.
fn the_equations_of_an_alias_set(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
    members: &[(&str, bool)],
    class_name: &str,
    class: &ClassDef,
    never_joined: &HashSet<String>,
    stated_outright: &HashSet<String>,
) -> Vec<EquationItem> {
    let mut added = Vec::new();
    // A causal connector nothing else is joined to takes its
    // value from outside the model, the same reading as an
    // unconnected `input` member below: the set of one says
    // nobody inside writes it, and what it stands at is its
    // own declared start. A valve whose control signal the
    // example never wires is not a model short of an
    // equation; it is a model waiting on its environment.
    if members.len() == 1
        && class.alias_causality == Causality::Input
        && never_joined.contains(members[0].0)
        && !stated_outright.contains(members[0].0)
        && !(members[0].0.contains('.') && declared_for_the_user(registry, class_name))
    {
        let value = the_value_it_stands_at(acc, members[0].0);
        added.push(EquationItem {
            lhs: Expr::Ref(members[0].0.to_string()),
            rhs: value,
            origin: String::new(),
        });
        return added;
    }
    let source = the_source_of_an_alias_set(registry, acc, members);
    for other in members.iter() {
        if other == source {
            continue;
        }
        added.push(EquationItem {
            lhs: Expr::Ref(other.0.to_string()),
            rhs: Expr::Ref(source.0.to_string()),
            origin: String::new(),
        });
    }
    // The one name the set leaves standing is the source, and
    // where the source is an `input` of the model itself,
    // nothing anywhere writes it. A value supplied from above
    // has no above at the top of the tree: the model was
    // flattened as the whole of the run. The set is joined
    // inward - a block hands its own `u` to the component
    // doing the work - so it is not one of the sets nothing
    // names, and the rule for those does not reach it. What it
    // stands at is the same as there: its own declared start.
    //
    // Unless something in the set is written by name already.
    // A signal the model states outright - a source's `y = 2 *
    // time`, written by its own class rather than declared as
    // an output - is what the whole set carries, and the port
    // it reaches is reading that value rather than waiting on
    // one. Given a start as well, the set has two definitions
    // and one of them has nothing left to determine.
    let written_inside = members
        .iter()
        .any(|(path, _)| stated_outright.contains(*path));
    if handed_down_from_above(registry, acc, source.0) && !written_inside {
        let value = the_value_it_stands_at(acc, source.0);
        added.push(EquationItem {
            lhs: Expr::Ref(source.0.to_string()),
            rhs: value,
            origin: String::new(),
        });
    }
    added
}

/// Which node of the overconstrained graph of 9.4 a member of a
/// connection set stands in, or `None` where it stands in none.
///
/// The graph is drawn over the record, and the member may be a field of
/// it: the node is `plug.reference` where the member is
/// `reference.gamma`.
///
/// A connector of a record that carries an `equalityConstraint` is a
/// node of that graph whether a `branch` names it or not. Gathering the
/// nodes from the clauses alone missed every connector a component
/// merely passes through - `PlugToPins_p` joins its outer plug to an
/// array of inner ones and writes no branch of its own - and a node the
/// tree cannot see neither carries the tree nor closes a loop, so the
/// ring beyond it was written out as an equality and the model came out
/// over-determined.
///
/// This reading was written out twice in one body, once for the
/// spanning tree and once for the probe that says which ring the tree
/// closed, and the two spellings had already begun to part: the second
/// answered the empty string where the first answered nothing at all.
/// A probe that reads a node differently from the walk it reports on is
/// a probe that lies about the walk, which is worse than no probe.
fn the_node_a_member_stands_in(known: &SetContext, path: &str, member: &str) -> Option<String> {
    let whole = the_member_of(path, member);
    let record = member.split('.').next().unwrap_or_default();
    match whole.rsplit_once('.') {
        Some((node, _)) if known.in_the_graph(node) => Some(node.to_string()),
        _ if known.in_the_graph(&whole) => Some(whole),
        _ if record.is_empty() => None,
        _ => Some(format!("{path}.{record}")),
    }
}

/// What a name nothing writes stands at: its own declared start, and
/// where it has none, the value its type begins the run at.
///
/// Three places asked this and each wrote the answer out again: an
/// `input` member of a connector nothing is joined to, an alias
/// connector in the same position, and the source of an alias set that
/// is the model's own `input`. All three are the same reading - the set
/// of one says nobody inside the model writes this name, and the
/// environment of this run writes nothing either, so it stands where it
/// was declared to start.
///
/// The zero is the value and not the absence of one. A name that
/// reaches here is a name the connection has just decided nothing
/// determines, and a `Real` with no `start` of its own begins the run at
/// zero by the specification - the same reading the compiler gives a
/// state variable whose start nobody wrote. Where instead the value
/// cannot be worked out, the caller refuses; it never arrives here.
fn the_value_it_stands_at(acc: &Flat, name: &str) -> Expr {
    let declared = acc.components.iter().find(|c| c.name == name);
    match declared.and_then(|c| c.start.clone()) {
        Some(start) => start,
        None => match declared.map(|c| c.type_name.as_str()) {
            Some("Boolean") => Expr::Bool(false),
            _ => Expr::Number(0.0),
        },
    }
}

/// What the model states outright, by name on the left of an equation.
/// An `input` nothing is joined to is given its start value by the
/// joining, and a name the model already defines must not be given a
/// second definition: `outflow1.open = valveControl` is the model
/// speaking for one of the two.
///
/// Not a block's equation about its own input, though. `u1 = u2` in
/// `InverseBlockConstraints` relates two values handed in from outside;
/// it writes neither, whichever side it happens to put first. Read as a
/// definition, a top-level input joined to `u1` took no start because
/// something inside was thought to write it, and the model came out one
/// equation short. Whose equation it is comes from where it was
/// written, and whether the name is an input from its connector, never
/// from how the name is spelt.
///
/// Only where the other side is an input of the same block too. An
/// adaptor writes `u1 = 0` for an input its configuration leaves
/// unconnected, and that does give the input its value: read as no
/// definition, the input took its start as well and the model came out
/// with two equations for it.
///
/// Moved out of `join_the_connections` unchanged, the two readings it
/// rules out with it: they were closures of that function and nothing
/// else in it called them.
fn what_the_model_states_outright(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
) -> HashSet<String> {
    let own_input = |equation: &EquationItem, name: &str| {
        !equation.origin.is_empty()
            && std::env::var_os("OXIDELICA_OWN_INPUT_STATES").is_none()
            && name
                .strip_prefix(equation.origin.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|port| !port.contains('.'))
            && acc
                .connectors
                .get(name)
                .and_then(|of| registry.get(of.as_str()))
                .is_some_and(|of| of.alias_causality == Causality::Input)
    };
    // Nor the model's own input equated, at the top level, to another
    // name. `h = state.h` in a medium's `BaseProperties` relates the
    // value handed in to a record the model computes from it, and the
    // order the two were written in says nothing about which is given.
    let top_input_alias = |equation: &EquationItem, name: &str| {
        equation.origin.is_empty()
            && std::env::var_os("OXIDELICA_TOP_INPUT_ALIAS_STATES").is_none()
            && !name.contains('.')
            && matches!(&equation.rhs, Expr::Ref(_))
            && acc
                .connectors
                .get(name)
                .and_then(|of| registry.get(of.as_str()))
                .is_some_and(|of| of.alias_causality == Causality::Input)
    };
    acc.equations
        .iter()
        .filter_map(|equation| match &equation.lhs {
            Expr::Ref(name)
                if !(own_input(equation, name)
                    && matches!(&equation.rhs, Expr::Ref(other) if own_input(equation, other)))
                    && !top_input_alias(equation, name) =>
            {
                Some(name.clone())
            }
            _ => None,
        })
        .collect()
}

/// Whether a causal connector is one a class declares for itself,
/// rather than one a package hands to everybody. That is how a class
/// says which of its values the class using it must supply. A medium's
/// `BaseProperties` declares `InputAbsolutePressure` and its two
/// neighbours inside itself for exactly that: of `p`, `h` and `Xi` the
/// volume around it writes two, by equations that need not name either
/// on the left - `m = fluidVolume * medium.d` decides `p` through the
/// density. Such an input of a component is the level above's to
/// supply, and a start given as well is a second definition: thirty
/// models of the fluid and media libraries came out with one equation
/// too many that way. The connector's owner is the class the parser
/// minted it beside, and its kind is asked of the registry. The input
/// of a model's own top level is not reached here, and neither is a
/// connector of a package.
///
/// Moved out of `join_the_connections` unchanged, with the registry it
/// used to capture handed to it instead. It has one caller and stands
/// outside because what it answers is a question about a class rather
/// than about a connection.
fn declared_for_the_user(registry: &HashMap<&str, &ClassDef>, connector: &str) -> bool {
    std::env::var_os("OXIDELICA_LOCAL_INPUT_START").is_none()
        && connector
            .rsplit_once('.')
            .and_then(|(owner, _)| registry.get(owner))
            .is_some_and(|owner| owner.kind != ClassKind::Package)
}

/// Which ports the model already writes about by hand. A port the
/// level above says nothing about carries nothing and is set to zero;
/// one that level writes equations against - the flow named outright,
/// rather than joined - is spoken for, and a zero would be one equation
/// more than the model has unknowns.
///
/// Two ways of being spoken for, and reading only the first cost
/// fourteen machines. The level *above* the port writing anything at
/// all about it is one: an enclosing model that sets a port's pressure
/// and enthalpy by hand has taken the port in charge instead of
/// connecting it, and a zero there is one equation too many. The port's
/// own class writing about it is not - a machine reads its support
/// angle in a binding of its own,
/// `phiMechanical = flange.phi - internalSupport.phi`, which says
/// nothing about who takes the reaction torque, and counting it
/// withheld the zero that torque was owed. What silences the port from
/// inside is the flow itself being named, since that is the equation a
/// zero would duplicate.
///
/// Moved out of `join_the_connections` unchanged.
fn the_ports_the_model_speaks_for(
    acc: &Flat,
    flow_members: &HashSet<(String, String)>,
) -> HashSet<String> {
    let mut spoken_for: HashSet<String> = HashSet::new();
    for equation in &acc.equations {
        let mut refs = Vec::new();
        equation.lhs.collect_refs(&mut refs);
        equation.rhs.collect_refs(&mut refs);
        for name in refs {
            let Some((path, member)) = name.rsplit_once('.') else {
                continue;
            };
            // The instance holding the port: an equation written there
            // is the port's own class speaking, and anywhere else is
            // the level above.
            // Inside means the owner's own subtree, not the owner
            // alone: a modifier written in the owner's class on one of
            // its parts, `Shape s(r = m.r)`, is an equation of `s` by
            // origin and still the port's own class speaking. Read as
            // the level above, every multibody joint that draws its
            // frames lost the zero owed to the flow through an open
            // frame, six equations a frame.
            // `OXIDELICA_NO_OWN_SUBTREE_SEAM` keeps the old reading.
            let from_above = match path.rsplit_once('.') {
                Some((owner, _)) if own_subtree_seam() => {
                    equation.origin != owner
                        && !(equation.origin.len() > owner.len()
                            && equation.origin.starts_with(owner)
                            && equation.origin.as_bytes()[owner.len()] == b'.')
                }
                Some((owner, _)) => equation.origin != owner,
                None => true,
            };
            // The flow is spoken for from inside only where it stands
            // alone on one side of the equation, since that is an
            // equation for the flow and a zero would be a second one.
            // Read in a product - the power `axis.f*der(axis.s)` that
            // a part reports through an open axis - it is used and
            // not given, and the zero is still the equation it is
            // owed.
            let flow_named = flow_members.contains(&(path.to_string(), member.to_string()))
                && (matches!(&equation.lhs, Expr::Ref(n) if n == name)
                    || matches!(&equation.rhs, Expr::Ref(n) if n == name));
            if from_above || flow_named {
                spoken_for.insert(path.to_string());
            }
        }
    }
    spoken_for
}

/// The connection sets themselves: union-find over the ordered paths,
/// each set's members in order and the sets in order of their first
/// member.
///
/// The order is the whole point of taking the paths in order above.
/// Sorting inside a set is not enough - the sequence of sets is what
/// decides the order the equations are written in, and so which
/// equation the index reduction finds left over.
///
/// Moved out of `join_the_connections` unchanged, but for the loop over
/// the joins now reading a slice where it read a vector of its own.
fn the_connection_sets<'p>(
    paths: &'p [(String, bool)],
    joined: &[JoinedEnds],
) -> Result<Vec<Vec<(&'p str, bool)>>, String> {
    let index: HashMap<(&str, bool), usize> = paths
        .iter()
        .map(|(p, side)| (p.as_str(), *side))
        .zip(0..)
        .collect();
    let mut parent: Vec<usize> = (0..paths.len()).collect();
    fn find(parent: &mut Vec<usize>, i: usize) -> usize {
        if parent[i] != i {
            let root = find(parent, parent[i]);
            parent[i] = root;
        }
        parent[i]
    }
    for ((a, out_a), (b, out_b)) in joined {
        let (&ia, &ib) = match (
            index.get(&(a.as_str(), *out_a)),
            index.get(&(b.as_str(), *out_b)),
        ) {
            (Some(ia), Some(ib)) => (ia, ib),
            _ => {
                return Err(format!(
                    "connect({a}, {b}): both sides must be connector instances"
                ))
            }
        };
        let (ra, rb) = (find(&mut parent, ia), find(&mut parent, ib));
        if ra != rb {
            parent[ra] = rb;
        }
    }
    let mut sets: HashMap<usize, Vec<(&str, bool)>> = HashMap::new();
    for (i, (path, side)) in paths.iter().enumerate() {
        sets.entry(find(&mut parent, i))
            .or_default()
            .push((path.as_str(), *side));
    }

    // And the sets themselves in order, by the first connector each
    // holds. Sorting inside a set is not enough: the sequence of sets
    // is what decides the order the equations are written in.
    let mut sets: Vec<Vec<(&str, bool)>> = sets
        .into_values()
        .map(|mut members| {
            members.sort();
            members
        })
        .collect();
    sets.sort();
    Ok(sets)
}

/// Which connectors stand inside another connector, by the path of the
/// outer one, the members of each in order.
///
/// A connector that holds connectors - the thermal port of a machine
/// holds a heat port per winding - is joined by them: a `connect` of
/// two such ports joins the heat ports in pairs, and each pair carries
/// the temperature and the heat flow. Written against the ports
/// themselves the equations would name something no component of the
/// flat model is called.
///
/// Moved out of `join_the_connections` unchanged, except that the table
/// of connectors is named as the argument it always was. It is asked
/// for `acc.connectors` alone and not for the whole of `acc`, which is
/// what lets the answer outlive the call: the joining writes equations
/// into the same `acc` with this table still in its hand.
fn the_ports_inside_ports(connectors: &HashMap<String, String>) -> HashMap<&str, Vec<&str>> {
    let mut inside: HashMap<&str, Vec<&str>> = HashMap::new();
    for path in connectors.keys() {
        if let Some(cut) = path.rfind('.') {
            let (outer, member) = (&path[..cut], &path[cut + 1..]);
            if connectors.contains_key(outer) {
                inside.entry(outer).or_default().push(member);
            }
        }
    }
    for members in inside.values_mut() {
        members.sort_unstable();
    }
    inside
}

/// The two ends of one join: the path of each connector and the side of
/// the class boundary it was joined from. A port joined from both sides
/// is two members of two sets, so the side travels with the path
/// everywhere below and is never dropped to key a set by the path
/// alone.
type JoinedEnds = ((String, bool), (String, bool));

/// The `connect` clauses with every port of ports cut open into the
/// pairs its members make, each end still carrying the side of the
/// class boundary it was written from.
///
/// Moved out of `join_the_connections` unchanged.
fn the_connects_cut_open(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
    inside: &HashMap<&str, Vec<&str>>,
) -> Vec<JoinedEnds> {
    let mut joined = Vec::new();
    for (a, out_a, b, out_b) in &acc.connects {
        // A side that names no connector at all is somebody else's
        // complaint to make, a few lines below.
        let of = |path: &String| inside.get(path.as_str()).cloned().unwrap_or_default();
        let (inside_a, inside_b) = (of(a), of(b));
        match inside_a.is_empty() || inside_a != inside_b {
            true => joined.push(((a.clone(), *out_a), (b.clone(), *out_b))),
            // A port of ports is joined by its members, and each
            // member stands on the side its own port stands on: the
            // members of a boundary port are boundary ports too, one
            // per phase, and cutting the join open must not lose
            // which side of the class each end was written from.
            // And a port of ports may hold more than ports: a
            // quasi-static plug carries a pin per phase *and* a
            // reference angle, so cutting the join into the pins
            // alone drops the angle on the floor. The outer pair is
            // joined as well, and the equality loop below passes over
            // the members their own pairs already speak for.
            false => {
                joined.extend(inside_a.iter().map(|member| {
                    (
                        (format!("{a}.{member}"), *out_a),
                        (format!("{b}.{member}"), *out_b),
                    )
                }));
                // Only where the port carries something that is not
                // a port itself. An expandable bus holds nothing but
                // signals, and every one of those is a connector
                // joined in a set of its own: joining the pair of
                // buses as well would state each of them twice - and
                // whether a bus member is a connector is known only
                // after the bus has been filled, so the expandable
                // ones are read off the class rather than guessed at.
                // A quasi-static plug holds a reference angle beside
                // its pins, and that angle is what the outer pair is
                // joined for.
                let a_bus = registry
                    .get(acc.connectors[a.as_str()].as_str())
                    .is_some_and(|class| class.expandable);
                let carries_more = !a_bus
                    && registry
                        .get(acc.connectors[a.as_str()].as_str())
                        .is_some_and(|class| {
                            connections::connector_members(registry, class)
                                .iter()
                                .any(|held| {
                                    let named = held.name.split('.').next().unwrap_or(&held.name);
                                    !inside_b.contains(&named)
                                })
                        });
                if carries_more {
                    joined.push(((a.clone(), *out_a), (b.clone(), *out_b)));
                }
            }
        }
    }
    joined
}

/// The connectors the `connect` statements name, each with the side of
/// the class boundary it was named from.
///
/// An end that names something which is not a connector at all is
/// somebody else's complaint to make, a few phases further on; this one
/// answers only what the sets are to be built over. The list comes back
/// in order and without repeats, because a connector joined twice from
/// the same side is one member of one set.
///
/// Moved out of `join_the_connections` unchanged.
fn the_connectors_the_joins_name(acc: &Flat, joined: &[JoinedEnds]) -> Vec<(String, bool)> {
    let mut paths: Vec<(String, bool)> = Vec::new();
    for ((a, out_a), (b, out_b)) in joined {
        for (path, outside) in [(a, out_a), (b, out_b)] {
            if acc.connectors.contains_key(path.as_str()) {
                paths.push((path.clone(), *outside));
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

/// The connectors no `connect` names anywhere, each taken on its
/// inside.
///
/// One of those is a connector on its own: it keeps its inside
/// standing, so that the flow through it is set to zero below.
///
/// The order is the one a hash map hands its keys back in, and that
/// differs in every process. The caller sorts what it builds out of
/// this, and nothing may read the order it arrives in.
///
/// Moved out of `join_the_connections` unchanged.
fn the_connectors_no_join_names(acc: &Flat, named: &[(String, bool)]) -> Vec<(String, bool)> {
    let joined_paths: HashSet<&str> = named.iter().map(|(path, _)| path.as_str()).collect();
    acc.connectors
        .keys()
        .filter(|path| !joined_paths.contains(path.as_str()))
        .map(|path| (path.clone(), false))
        .collect()
}

/// The ports of a submodel its own class joined and the level above
/// left alone, each taken on the half that is missing.
///
/// A port its own class joins from the inside, and the level above
/// leaves alone, carries nothing through: there is nothing outside it
/// to take the flow. Its outside half stands as a set of one, and the
/// flow through it is set to zero below - "not connected from the
/// outside". Without this the port has one half where it should have
/// two, and the flow it carries is a variable no equation names.
///
/// The list is put in order before it goes back, because the table it
/// is read out of is a hash map and hands its keys back differently in
/// every process.
///
/// Moved out of `join_the_connections` unchanged.
fn the_submodel_ports_the_level_above_left(
    sides: &HashMap<&str, (bool, bool)>,
    spoken_for: &HashSet<String>,
) -> Vec<(String, bool)> {
    let mut half_seams: Vec<(String, bool)> = sides
        .iter()
        .filter(|(path, (has_inside, has_outside))| {
            // A port of the top model has no level above it to be
            // joined from, and closes its own count without one.
            *has_outside && !has_inside && path.contains('.') && !spoken_for.contains(**path)
        })
        .map(|(path, _)| ((*path).to_string(), false))
        .collect();
    half_seams.sort();
    half_seams
}

/// Which sides of the class boundary each connector was joined from:
/// the inside first and the outside second, which a bare pair of
/// Booleans is otherwise read either way round.
///
/// A port joined from both sides is two members of two sets, and that
/// is what the pair is for. A port joined from one side has one member,
/// and the two seam phases read this table to find the ports left with
/// one half where they should have two.
///
/// Moved out of `join_the_connections` unchanged.
fn the_sides_each_is_joined_from(named: &[(String, bool)]) -> HashMap<&str, (bool, bool)> {
    let mut sides: HashMap<&str, (bool, bool)> = HashMap::new();
    for (path, outside) in named {
        let seen = sides.entry(path.as_str()).or_insert((false, false));
        match outside {
            true => seen.1 = true,
            false => seen.0 = true,
        }
    }
    sides
}

/// Which member of which port carries flow, so that a port can tell an
/// equation about its potential from one about its flow.
///
/// A connector whose class the registry does not hold contributes
/// nothing: this answers which members carry flow, and is not where a
/// class nobody can find is complained about.
///
/// Moved out of `join_the_connections` unchanged.
fn the_members_that_carry_flow(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
) -> HashSet<(String, String)> {
    acc.connectors
        .iter()
        .filter_map(|(path, class_name)| {
            let class = registry.get(class_name.as_str())?;
            Some(
                connector_members(registry, class)
                    .into_iter()
                    .filter(|member| member.flow)
                    .map(|member| (path.clone(), member.name))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}

/// The ports a definition of the model's own silences.
///
/// What silences a port is the model writing a definition against it -
/// a member of it standing alone on the left of an equation. A ground
/// written as a port of the top model with `g.v = 0` is such a port:
/// the model has taken it in charge as its reference, and the current
/// it draws is exactly what the connection sum is there to find, so a
/// zero would be one equation more than the model has unknowns.
///
/// Merely being read is not it: the four-pin interface of the
/// electrical library writes `i1 = p1.i` to give the port current a
/// name, which introduces `i1` and determines that. A port silenced by
/// a reading of itself is a port left one equation short, which is the
/// whole opAmp family.
///
/// Moved out of `join_the_connections` unchanged.
fn the_ports_a_definition_silences(acc: &Flat) -> HashSet<&str> {
    acc.equations
        .iter()
        .filter_map(|equation| match &equation.lhs {
            Expr::Ref(name) => name.rsplit_once('.'),
            _ => None,
        })
        .filter_map(|(path, _)| acc.connectors.get_key_value(path).map(|(known, _)| known))
        .map(String::as_str)
        .collect()
}

/// The ports of the top model nothing can join from outside, each taken
/// on the half that is missing.
///
/// The same seam a submodel port is left with, at the other end of the
/// tree. A port of the model being flattened is joined from inside by
/// that model's own `connect` and from outside by nobody - there is no
/// level above, because this model is the whole of the run. Nothing
/// outside it is there to take the flow, so its outside half stands as
/// a set of one and the flow through it is zero, exactly as for a
/// submodel port the level above left alone. Without this the port
/// carries a flow no equation names, and the model is refused as
/// unbalanced: an operational amplifier circuit written as a reusable
/// block with `p1`, `p2`, `n1` and `n2` of its own is short precisely
/// four equations, one per port.
///
/// Only a port that carries flow. A causal connector - a block's
/// `RealInput` - has no flow to zero, and the rule for a set of one
/// already gives it the value it waits on from outside. And only a
/// port the model says nothing about, which is what the ports a
/// definition silences are handed in for.
///
/// The list is put in order before it goes back, for the reason the
/// other seam gives.
///
/// Moved out of `join_the_connections` unchanged.
fn the_top_ports_with_no_level_above(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
    sides: &HashMap<&str, (bool, bool)>,
    by_hand: &HashSet<&str>,
) -> Vec<(String, bool)> {
    let mut top_seams: Vec<(String, bool)> = sides
        .iter()
        .filter(|(path, (has_inside, has_outside))| {
            *has_inside
                && !*has_outside
                && is_a_port_of_the_top(&acc.connectors, path)
                && !by_hand.contains(**path)
                && acc
                    .connectors
                    .get(**path)
                    .and_then(|of| registry.get(of.as_str()))
                    .is_some_and(|of| connector_members(registry, of).iter().any(|m| m.flow))
        })
        .map(|(path, _)| ((*path).to_string(), true))
        .collect();
    top_seams.sort();
    top_seams
}

/// A connector that carries stream variables carries exactly one flow.
///
/// A stream variable rides on the one flow variable of its connector;
/// without exactly one, `inStream` has no weights.
///
/// Moved out of `join_the_connections` unchanged.
fn the_stream_connector_has_one_flow(held: &[Component], class_name: &str) -> Result<(), String> {
    if held.iter().any(|c| c.stream) {
        let flows = held.iter().filter(|c| c.flow).count();
        if flows != 1 {
            return Err(format!(
                "connector `{class_name}` carries stream variables, so it needs \
                 exactly one flow variable, found {flows}"
            ));
        }
    }
    Ok(())
}

/// Every connector in one set holds the same members as the first.
///
/// Connectors in one set must match in shape, not in name: a signal
/// output and a signal input are different classes with the same
/// members, and connecting them is the whole point.
///
/// The multibody frames are one `Frame` with the position, the
/// orientation and the two flows, and `Frame_a` and `Frame_b` add
/// nothing to it but an icon; a flow nobody sums is a variable no
/// equation ever names.
///
/// Moved out of `join_the_connections` unchanged.
fn the_set_members_agree_in_shape(
    registry: &HashMap<&str, &ClassDef>,
    acc: &Flat,
    members: &[(&str, bool)],
    class_name: &str,
    class: &ClassDef,
) -> Result<(), String> {
    let shape = |class: &ClassDef| -> Vec<(String, bool, bool)> {
        let mut members: Vec<(String, bool, bool)> = connector_members(registry, class)
            .iter()
            .map(|c| (c.name.clone(), c.flow, c.stream))
            .collect();
        members.sort();
        members
    };
    let wanted = shape(class);
    for member in members.iter() {
        let other = registry[acc.connectors[member.0].as_str()];
        if shape(other) != wanted {
            return Err(format!(
                "connection set {members:?} joins `{class_name}` to `{}`, \
                 which have different members",
                other.name
            ));
        }
    }
    Ok(())
}

/// The set each connector stands in as an inside connector, which is
/// its parent's.
fn the_parent_sets(sets: &[Vec<(&str, bool)>]) -> HashMap<String, Vec<(String, bool)>> {
    let mut parents = HashMap::new();
    for members in sets {
        let owned: Vec<(String, bool)> = members.iter().map(|(p, o)| (p.to_string(), *o)).collect();
        for (path, _) in members.iter().filter(|(_, outside)| !*outside) {
            parents.insert(path.to_string(), owned.clone());
        }
    }
    parents
}

/// Every `inStream` and `actualStream` of the flat model answered from
/// the connection sets: what a port hears is what stands in the node
/// with it, and a port on a boundary stands in two.
///
/// Moved out of `join_the_connections` unchanged. It was the tail of
/// that function and the one phase there that only reads the sets,
/// which is why it is the first to come out: everything above it both
/// reads and writes them.
fn resolve_the_streams(
    registry: &HashMap<&str, &ClassDef>,
    sets: &[Vec<(&str, bool)>],
    acc: &mut Flat,
) -> Result<(), String> {
    // The connector classes are asked in the order of their names and
    // each once. Asked in the order of the table they stopped wherever
    // the table's random order put the first class with a stream, and
    // each class asked before it looks names up: the count of names a
    // flattening asked for came out different from one run of the same
    // model to the next (`TestControlledPump`, 14012620 and 14012617),
    // and the line of work is a promise that it does not.
    let connector_classes: std::collections::BTreeSet<&str> =
        acc.connectors.values().map(String::as_str).collect();
    let any_streams = connector_classes.iter().any(|class_name| {
        connector_members(registry, registry[*class_name])
            .iter()
            .any(|c| c.stream)
    });
    if any_streams {
        let mut node_of: HashMap<String, Vec<String>> = HashMap::new();
        let mut side_in: HashMap<(String, String), bool> = HashMap::new();
        for members in sets.iter() {
            for member in members.iter() {
                for other in members.iter() {
                    side_in.insert((member.0.to_string(), other.0.to_string()), other.1);
                }
                // What a port hears is what stands in the node with
                // it, and a port on the boundary stands in two: the
                // set its own class joins it into and the set its
                // parent does. `inStream` inside that class reads
                // both, since what comes in through the port is part
                // of what the components inside it hear.
                node_of
                    .entry(member.0.to_string())
                    .or_default()
                    .extend(members.iter().map(|m| m.0.to_string()));
            }
        }
        let parent_set = the_parent_sets(sets);
        let context = StreamContext {
            parent_set: &parent_set,
            nodes: node_of,
            side_in,
            connectors: &acc.connectors,
            outside: &acc.outside,
            registry,
        };
        for equation in &mut acc.equations {
            equation.lhs = resolve_streams(&equation.lhs, &context)?;
            equation.rhs = resolve_streams(&equation.rhs, &context)?;
        }
        for equation in &mut acc.initial_equations {
            equation.lhs = resolve_streams(&equation.lhs, &context)?;
            equation.rhs = resolve_streams(&equation.rhs, &context)?;
        }
        for clause in &mut acc.when_clauses {
            for branch in &mut clause.branches {
                branch.condition = resolve_streams(&branch.condition, &context)?;
                for action in &mut branch.actions {
                    match action {
                        WhenAction::Assign(_, value)
                        | WhenAction::Reinit(_, value)
                        | WhenAction::TupleAssign(_, value) => {
                            *value = resolve_streams(value, &context)?;
                        }
                        // A check made at the event may ask after a
                        // stream the same way an assignment may.
                        WhenAction::Assert(condition, _) => {
                            *condition = resolve_streams(condition, &context)?;
                        }
                        // A call on its own is taken apart while
                        // flattening, which keeps the checks its body
                        // makes and nothing of the call.
                        WhenAction::Terminate(_) | WhenAction::Call(..) => {}
                        // Taken apart while flattening, so neither a
                        // loop nor a choice is left.
                        WhenAction::Loop(_) | WhenAction::Choice(_) => {}
                    }
                }
            }
        }
        for (condition, _) in &mut acc.asserts {
            *condition = resolve_streams(condition, &context)?;
        }
        for conditional in &mut acc.conditional {
            for condition in &mut conditional.conditions {
                *condition = resolve_streams(condition, &context)?;
            }
            for branch in &mut conditional.branches {
                for equation in branch {
                    equation.lhs = resolve_streams(&equation.lhs, &context)?;
                    equation.rhs = resolve_streams(&equation.rhs, &context)?;
                }
            }
        }
    }

    Ok(())
}

/// What the connections answer once they are all in: which ports are
/// roots of the overconstrained graph, and how many connections named
/// each port.
struct GraphAnswers {
    roots: HashMap<String, bool>,
    rooted: HashMap<String, bool>,
    connected: HashMap<String, f64>,
}

/// The two questions a model may ask about its own connections, and
/// the checks a connector's declaration asked for.
///
/// An overconstrained graph is broken open before anything else looks
/// at it, and `Connections.isRoot` is answered from what that came to.
/// `cardinality` is answered from the same place: how many `connect`
/// equations named a port. This is the last moment either answer is
/// known.
///
/// Moved out of `flatten` unchanged.
fn what_the_graph_answers(
    connection_graph: &[GraphClause],
    connects: &[(String, bool, String, bool)],
    already: &HashMap<String, bool>,
    connect_rules: &[(String, Vec<Expr>)],
    model: &Model,
) -> Result<GraphAnswers, String> {
    // An overconstrained graph is broken open before anything else
    // looks at it, and `Connections.isRoot` is answered from what that
    // came to. `cardinality` is answered from the same place: how many
    // `connect` equations named a port. Both are questions about the
    // connections, and this is the last moment the answers are known.
    let roots = choose_roots(connection_graph, connects)?;
    // `Connections.rooted` is answered from the same graph, by depth:
    // which end of a branch the roots sit above. It is computed here,
    // where the graph is still whole, and refuses a node it has no
    // answer for rather than leave a bare call to be read as false.
    let rooted = connections::graph_rooted(connection_graph, connects, &roots, model)?;
    // The second pass was built on the roots the first pass's graph
    // gave. If building on them drew a different graph, the model asks
    // the graph a question whose answer changes the graph, and there is
    // no answer to give.
    if !already.is_empty() && &roots != already {
        return Err(
            "the model asks `Connections.isRoot` where the answer changes the graph it is \
             asked about"
                .to_string(),
        );
    }
    let connected = tally(connects);
    // What a connector's declaration asked of the connections to it.
    // The chapter says these make it an error rather than leaving it to
    // the tool, so they are checked here, where how often each port was
    // named is already known.
    for (port, said) in connect_rules {
        let times = connected.get(port).copied().unwrap_or(0.0);
        if let Some(why) = annotation_says(said, "mustBeConnected") {
            if times == 0.0 {
                return Err(match why.is_empty() {
                    true => format!("`{port}` must be connected, and nothing connects to it"),
                    false => format!("`{port}` must be connected: {why}"),
                });
            }
        }
        if let Some(why) = annotation_says(said, "mayOnlyConnectOnce") {
            if times > 1.0 {
                return Err(match why.is_empty() {
                    true => format!(
                        "`{port}` may only be connected once, and {times} \
                                     connections name it"
                    ),
                    false => format!("`{port}` may only be connected once: {why}"),
                });
            }
        }
    }

    Ok(GraphAnswers {
        roots,
        rooted,
        connected,
    })
}

/// An `if` expression whose condition the parameters already settled,
/// replaced by the branch that stands.
///
/// A structural parameter decides a shape, and the layer of conditional
/// declarations reads it that way: `RealOutput pder if use_pder` with
/// `use_pder = false` leaves no connector behind. An `if` *expression*
/// on the same parameter was not read with the same knowledge, so
/// `y1 = if use_pder then der(y) else 0` kept `der(y)` - and with `y1`
/// itself then feeding `y2 = if ... then der(y1) else 0`, the model was
/// owed a derivative of something no equation ever moved. Thirteen
/// adaptors of the standard library stood there.
///
/// Only a *structural* parameter is read this way, and that is the
/// whole of the narrowing. An ordinary parameter settles to a number
/// too, but it is a number the run is meant to be handed again: folding
/// `if high then {1, 2} else {3, 4}` would build one model where the
/// declaration promised two. `Evaluate = true` is the declaration
/// saying the opposite - that this value is part of the structure - and
/// it is the same word the layer of conditional declarations acts on
/// one storey below. So the two layers now read the same annotation,
/// which is what they should have agreed on from the start.
///
/// Only a condition the parameters answer outright is folded. A
/// condition the run decides is left exactly as written: what the
/// compiler cannot settle it must not pretend to have settled, and a
/// branch chosen wrongly is a wrong number where a refusal was owed.
fn fold_structural_ifs(model: &mut Model, consts: &HashMap<String, f64>) {
    let structural: HashMap<String, f64> = model
        .components
        .iter()
        .filter(|component| {
            matches!(component.variability, Variability::Parameter)
                && component.annotations.iter().any(|entry| {
                    matches!(entry, Expr::NamedArg(name, value)
                        if name == "Evaluate" && matches!(value.as_ref(), Expr::Bool(true)))
                })
        })
        .filter_map(|component| {
            let value = consts.get(&component.name)?;
            Some((component.name.clone(), *value))
        })
        .collect();
    if structural.is_empty() {
        return;
    }
    fn fold(expr: &Expr, consts: &HashMap<String, f64>) -> Expr {
        if let Expr::If(condition, then, otherwise) = expr {
            if let Some(truth) = const_eval(condition, consts) {
                let taken = if truth != 0.0 { then } else { otherwise };
                return fold(taken, consts);
            }
        }
        expr.map_children(&mut |child| fold(child, consts))
    }
    for equation in model
        .equations
        .iter_mut()
        .chain(model.initial_equations.iter_mut())
    {
        equation.lhs = fold(&equation.lhs, &structural);
        equation.rhs = fold(&equation.rhs, &structural);
    }
}

/// The graph's answers put wherever the model asked the question:
/// among the equations, inside the branches of an `if` that travel to
/// the compiler on their own, and in the assertions and `when` clauses
/// where `cardinality` is usually asked about an unconnected port.
///
/// Moved out of `flatten` unchanged.
fn say_what_the_graph_answered(
    model: &mut Model,
    conditional: &mut [ConditionalEquations],
    roots: &HashMap<String, bool>,
    rooted: &HashMap<String, bool>,
    connected: &HashMap<String, f64>,
) {
    let answer = |expr: &Expr| answer_graph_queries(expr, roots, rooted, connected);
    for equation in model
        .equations
        .iter_mut()
        .chain(model.initial_equations.iter_mut())
    {
        equation.lhs = answer(&equation.lhs);
        equation.rhs = answer(&equation.rhs);
    }
    // The branches of an `if` equation travel to the compiler apart
    // from the equations, and copies of them were what went through
    // the loop above. So they are answered where they live: the state
    // graph asks `if cardinality(inPort[i]) == 0` to decide what an
    // unconnected port stands at, and nothing later knows the count.
    for conditional in conditional.iter_mut() {
        for condition in &mut conditional.conditions {
            *condition = answer(condition);
        }
        for branch in &mut conditional.branches {
            for equation in branch.iter_mut() {
                equation.lhs = answer(&equation.lhs);
                equation.rhs = answer(&equation.rhs);
            }
        }
    }
    // An unconnected port is what `cardinality` is usually asked about,
    // and what it is usually asked about it in is an assertion.
    for (condition, _) in &mut model.asserts {
        *condition = answer(condition);
    }
    for clause in &mut model.when_clauses {
        for branch in &mut clause.branches {
            branch.condition = answer(&branch.condition);
            for action in &mut branch.actions {
                match action {
                    WhenAction::Assign(_, value)
                    | WhenAction::Reinit(_, value)
                    | WhenAction::TupleAssign(_, value) => {
                        *value = answer(value);
                    }
                    WhenAction::Assert(condition, _) => *condition = answer(condition),
                    // Taken apart while flattening, so none of these
                    // reaches a flat model.
                    WhenAction::Terminate(_)
                    | WhenAction::Call(..)
                    | WhenAction::Loop(_)
                    | WhenAction::Choice(_) => {}
                }
            }
        }
    }
}

/// An `if` decided on a tick merged into one equation per name, where
/// that is all the `if` says.
///
/// An `if` whose condition reads `previous` is decided on a tick, and
/// the modes the compiler settles while running know nothing of ticks:
/// its branches were set aside for that layer, never reached the
/// partitions, and what they assign was left to nobody - the
/// tick-based `Sine` and `Pulse` count their ticks in exactly such an
/// `if`. Where every branch assigns the same names, one each, the `if`
/// says no more than one equation per name, `x = if c then a else b`,
/// and that is what the partitions can lift. Whatever cannot be merged
/// is handed back as it was.
fn merge_the_ifs_decided_on_a_tick(model: &mut Model, undecided: &mut Vec<ConditionalEquations>) {
    if std::env::var_os("OXIDELICA_NO_MERGE_CLOCKED_IF").is_some() {
        return;
    }
    let mut kept = Vec::new();
    for conditional in undecided.drain(..) {
        match merged_on_a_tick(&conditional) {
            Some(equations) => model.equations.extend(equations),
            None => kept.push(conditional),
        }
    }
    *undecided = kept;
}

/// Each branch of an undecided `if` checked as it was written, against
/// the model it belongs to.
///
/// A mistake inside a branch the run may take is a mistake whether or
/// not the run takes it, and the branches travel to the compiler apart
/// from the equations, so the check of the flat model does not see
/// them. The model the branches are added to is a copy: what they are
/// checked in is not what the compiler goes on with.
fn check_the_model_with_its_branches(
    model: &Model,
    undecided: &[ConditionalEquations],
) -> Result<(), String> {
    if undecided.is_empty() {
        return Ok(());
    }
    let mut with_branches = model.clone();
    for conditional in undecided {
        for branch in &conditional.branches {
            with_branches.equations.extend(branch.iter().cloned());
        }
    }
    crate::check::verify(&with_branches)
}

/// The equation the language supplies where a stream's flow is zero.
///
/// A stream of components carrying enthalpy says nothing about which
/// enthalpy is which where the flow through it is zero, and the
/// language says what the missing equation is. An equation already
/// taken into a chain is left alone, for the reason written at
/// [`semilinear_chains`], which is what returns their indices.
fn supply_the_stream_equations_at_zero_flow(equations: &mut [EquationItem]) {
    let chained = semilinear_chains(equations);
    for (index, equation) in equations.iter_mut().enumerate() {
        if chained.contains(&index) {
            continue;
        }
        if let Some(rewritten) = semilinear_at_zero(equation) {
            *equation = rewritten;
        }
    }
}

/// A medium's constant that could not be folded into an equation
/// became a name instead, and the flat model has to declare it.
///
/// One per medium: two components redeclaring the same medium mean the
/// same number, which is what makes the name a name rather than a
/// copy, so a name already held is left alone rather than written
/// twice.
fn declare_the_minted_constants(components: &mut Vec<Component>) {
    for (name, value, unit) in constants::minted_constants() {
        if components.iter().any(|held| held.name == name) {
            continue;
        }
        components.push(Component {
            name,
            variability: Variability::Parameter,
            binding: Some(Expr::Number(value)),
            unit,
            ..machines::blank_component()
        });
    }
}

/// One more round over the parameters, now that every component of the
/// model has been built.
///
/// A parameter is settled while its own class is instantiated, against
/// the values known by then - and a binding may name a parameter of a
/// component built afterwards: `FixedTranslation r = {0, -1.6,
/// wheel.rTire}` is written before the wheel it reads. The neighbour
/// settles in its turn, and nothing went back to ask again, so a value
/// that was knowable all along stayed unknown.
///
/// The rounds run until nothing new comes of them, which is the same
/// shape the parameter settling inside a class already has. Only
/// bindings are read, and only where the name is still without a
/// value, so a settled number is never overwritten and a parameter the
/// run is meant to carry is not folded here.
fn settle_what_the_neighbours_now_answer(model: &Model, settled: &mut HashMap<String, f64>) {
    for _ in 0..MAX_DEPTH {
        let mut settled_any = false;
        for component in &model.components {
            if !matches!(component.variability, Variability::Parameter)
                || settled.contains_key(&component.name)
            {
                continue;
            }
            let Some(binding) = component.binding.as_ref() else {
                continue;
            };
            if let Some(value) = const_eval(binding, settled) {
                settled.insert(component.name.clone(), value);
                settled_any = true;
            }
        }
        if !settled_any {
            break;
        }
    }
}

/// Say which `Evaluate = true` offers the compiler had to decline.
///
/// `Evaluate = true` proposes that the compiler settle a parameter
/// rather than the run carry it. The specification's word is exactly
/// that - "the model developer proposes to utilize the value of the
/// parameter for symbolic processing" (MLS 18.3, the code-generation
/// chapter, beside `Inline` and `smoothOrder`) - and the one
/// consequence it attaches, that the value cannot be changed after
/// translation, follows from accepting the proposal rather than from
/// receiving it.
///
/// So an offer declined is no broken law. Where the value cannot be
/// worked out, the parameter stays an ordinary parameter of the run,
/// and what used to be a refusal is said as a warning: the sentence
/// naming which expression stopped the settling is the expensive part
/// and it is kept, but it is news rather than a verdict. Refusing was
/// a third behaviour the chapter never asks for, and no tool of record
/// answers this family with one - the fluid examples that stood here
/// flatten and simulate elsewhere.
fn note_the_evaluate_offers_declined(model: &Model, settled: &HashMap<String, f64>) {
    for component in &model.components {
        if !matches!(component.variability, Variability::Parameter)
            || annotation_says(&component.annotations, "Evaluate").is_none()
        {
            continue;
        }
        let asked = component.annotations.iter().any(|entry| {
            matches!(entry, Expr::NamedArg(name, value)
                if name == "Evaluate" && matches!(value.as_ref(), Expr::Bool(true)))
        });
        if asked && !settled.contains_key(&component.name) {
            // Which expression stopped it is the whole question a
            // person asks next, and looking it up by hand means
            // finding the declaration in a library of thousands.
            eprintln!(
                "note: `{}` asks to be evaluated before the run, and its value is not one \
                 the compiler can work out: {}; it is carried into the run instead",
                component.name,
                match &component.binding {
                    Some(binding) => bound_to_note(binding),
                    None => "it is bound to nothing".to_string(),
                }
            );
        }
    }
}

/// The branches of an undecided `if` appended to the equations, so
/// that the model can be counted whole.
///
/// What this leaves behind is an invariant with a hundred lines
/// between its two ends: from here until
/// `take_the_counted_branches_off_again` the branches are the tail of
/// `model.equations`, so nothing in between may change the length of
/// that list. Two phases do run in between - `fold_structural_ifs` and
/// `say_what_the_graph_answered` - and both rewrite equations in
/// place, adding and removing none, which is what makes the pairing
/// sound rather than lucky. Written down because it has been broken
/// once already, from the other end: lifting the clocked equations out
/// before the truncation left a `when` per clock at the tail, and the
/// truncation took equations the model still needed.
fn append_the_branches_for_counting(model: &mut Model, undecided: &[ConditionalEquations]) {
    for conditional in undecided {
        for branch in &conditional.branches {
            model.equations.extend(branch.iter().cloned());
        }
    }
}

/// The counted branches taken off again, before anything moves the
/// equations about. The other end of
/// `append_the_branches_for_counting`, where what must not happen in
/// between is written out.
fn take_the_counted_branches_off_again(model: &mut Model, undecided: &[ConditionalEquations]) {
    for conditional in undecided {
        for branch in &conditional.branches {
            model
                .equations
                .truncate(model.equations.len() - branch.len());
        }
    }
}

/// A name that stands for a slice, as the array of names it meant.
///
/// The name may be the array itself - `sum(gap.i_ss)` - or a member
/// read off one - `sum(rs.resistor.P)`. A name that is already an
/// element, `rs.resistor[1].R`, was written out by whoever knew the
/// shape, and saying so again would subscript it twice.
fn a_name_spread_over_its_elements(name: &str, known: &HashMap<&str, &Vec<i64>>) -> Option<Expr> {
    if name.contains('[') {
        return None;
    }
    let (shape, array, member) = match known.get(name) {
        Some(shape) => ((*shape).clone(), name.to_string(), None),
        None => member_of(name, known)
            .map(|(array, member)| (known[array.as_str()].clone(), array, Some(member)))?,
    };
    let items: Vec<Expr> = index_tuples(&shape)
        .into_iter()
        .map(|at| {
            let element = element_name(&array, &at);
            Expr::Ref(match &member {
                Some(member) => format!("{element}.{member}"),
                None => element,
            })
        })
        .collect();
    (!items.is_empty()).then_some(Expr::Array(items))
}

/// An operator under a reduction, written out and paired element by
/// element.
///
/// An operator under a reduction is applied element by element, so
/// what stands under it is as much a member slice as a name standing
/// alone: `sum(vs .* is)` is the machine's stator power over its
/// phases. Both sides are written out and paired, which is what lets
/// the reduction above find an array to fold rather than a product it
/// cannot open.
fn an_operator_spread_over_its_elements(
    expr: &Expr,
    known: &HashMap<&str, &Vec<i64>>,
) -> Option<Expr> {
    let (Expr::Elementwise(op, l, r) | Expr::Bin(op, l, r)) = expr else {
        return None;
    };
    let (Expr::Array(left), Expr::Array(right)) = (
        slices_written_out(l, known, true),
        slices_written_out(r, known, true),
    ) else {
        return None;
    };
    if left.len() != right.len() {
        return None;
    }
    Some(Expr::Array(
        left.into_iter()
            .zip(right)
            .map(|(a, b)| Expr::Bin(*op, std::sync::Arc::new(a), std::sync::Arc::new(b)))
            .collect(),
    ))
}

/// A reduction over a written-out slice, folded into arithmetic.
///
/// These are the operators that take an array and come to one number.
/// Nothing else may hold an array by the time flattening is over, so
/// only what a written-out slice can stand inside is followed at all.
fn a_reduction_folded_into_arithmetic(
    expr: &Expr,
    known: &HashMap<&str, &Vec<i64>>,
) -> Option<Expr> {
    let Expr::Call(name, args) = expr else {
        return None;
    };
    if !matches!(name.as_str(), "sum" | "max" | "min") {
        return None;
    }
    let [inside] = args.as_slice() else {
        return None;
    };
    let Expr::Array(items) = slices_written_out(inside, known, true) else {
        return None;
    };
    let mut over = items.into_iter();
    let first = over.next()?;
    Some(over.fold(first, |so_far, item| match name.as_str() {
        "sum" => Expr::Bin(
            BinOp::Add,
            std::sync::Arc::new(so_far),
            std::sync::Arc::new(item),
        ),
        other => Expr::Call(other.to_string(), vec![so_far, item]),
    }))
}

/// One expression with every member slice in it written out.
///
/// A name standing for a slice - `rs.resistor.LossPower`, read off
/// every element of an array of components - becomes the array of
/// names it always meant. An operator under a reduction is written out
/// element by element too, so the reduction above it has an array to
/// fold rather than a product it cannot open, and `sum`, `max` and
/// `min` over such an array are folded into arithmetic here because
/// nothing may hold an array once flattening is over.
///
/// `under_reduction` says whether what is being read stands inside one
/// of those three operators, which is the only place a written-out
/// slice can stand at all.
fn slices_written_out(
    expr: &Expr,
    known: &HashMap<&str, &Vec<i64>>,
    under_reduction: bool,
) -> Expr {
    // A written-out slice can only stand inside a reduction, so the
    // two spreadings are tried there and nowhere else.
    if under_reduction {
        if let Expr::Ref(name) = expr {
            if let Some(spread) = a_name_spread_over_its_elements(name, known) {
                return spread;
            }
        }
        if let Some(spread) = an_operator_spread_over_its_elements(expr, known) {
            return spread;
        }
    }
    if let Some(folded) = a_reduction_folded_into_arithmetic(expr, known) {
        return folded;
    }
    // And the same, further down, with nothing below a reduction.
    let recur = |e: &Expr| slices_written_out(e, known, false);
    match expr {
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        other => other.clone(),
    }
}

/// Write out every `a.b.c` still standing that names a member of an
/// array of components.
///
/// A value written on an `extends` may read one member off every
/// element of an array that belongs to a neighbour: a machine sums
/// `rs.resistor.LossPower` over its phases. Where that value is read,
/// the base is being built and the neighbour has not been instantiated
/// yet, so nothing there knows `rs.resistor` is an array and the name
/// travels out whole. By now everything is measured, so it is written
/// out here into the array of names it always meant.
fn settle_member_slices(model: &mut Model, shapes: &[(String, Vec<i64>)]) {
    let known: HashMap<&str, &Vec<i64>> = shapes
        .iter()
        .map(|(name, shape)| (name.as_str(), shape))
        .collect();
    if known.is_empty() {
        return;
    }
    // An equation between two whole arrays that nothing knew the
    // shape of when it was written - a connection between two
    // connectors holding a space phasor `Real v_[2]` - is one
    // equation per element, so it is taken apart rather than
    // rewritten in place.
    for equations in [&mut model.equations, &mut model.initial_equations] {
        let mut written = Vec::with_capacity(equations.len());
        for equation in equations.drain(..) {
            // A side that already names one element is not a whole
            // array, however whole the other side is: `is[2] =
            // plug_sp.pin.i` is the second element of the machine's
            // currents read off the second pin, and not three
            // equations about `is[2]`. Written out as three, two of
            // them are false and the model carries a surplus of them
            // to the balance check - which is what stood between
            // every induction machine and its run.
            if element_read(&equation.lhs, &known).is_some() {
                written.push(equation);
                continue;
            }
            let whole = whole_shape(&equation.lhs, &known)
                .into_iter()
                .chain(whole_shape(&equation.rhs, &known))
                .try_fold(None, |so_far: Option<Vec<i64>>, shape| match so_far {
                    Some(first) if first != shape => Err(()),
                    _ => Ok(Some(shape)),
                })
                .ok()
                .flatten()
                .map(|shape| index_tuples(&shape));
            match whole {
                Some(indices) if !indices.is_empty() => {
                    written.extend(indices.into_iter().map(|at| EquationItem {
                        lhs: per_element(&equation.lhs, &known, &at),
                        rhs: per_element(&equation.rhs, &known, &at),
                        origin: equation.origin.clone(),
                    }));
                }
                _ => written.push(equation),
            }
        }
        *equations = written;
    }
    for equation in model
        .equations
        .iter_mut()
        .chain(model.initial_equations.iter_mut())
    {
        // An equation already written out one element at a time -
        // `vs[2] = plug_sp.pin.v - plug_sn.pin.v`, where the left is
        // an array of this class and the right reads a member off an
        // array of components - wants the element of the same index
        // on both sides rather than the whole slice. The subscript
        // the left carries says which element that is.
        if let Some(at) = element_read(&equation.lhs, &known) {
            let (lhs, rhs) = (
                per_element(&equation.lhs, &known, &at),
                per_element(&equation.rhs, &known, &at),
            );
            equation.lhs = lhs;
            equation.rhs = rhs;
            continue;
        }
        equation.lhs = slices_written_out(&equation.lhs, &known, false);
        equation.rhs = slices_written_out(&equation.rhs, &known, false);
    }
}

/// The array a name reads a member off, longest prefix first: with
/// arrays inside arrays the innermost one owns the subscript.
fn member_of(name: &str, known: &HashMap<&str, &Vec<i64>>) -> Option<(String, String)> {
    let mut cut = name.rfind('.')?;
    loop {
        let (array, member) = (&name[..cut], &name[cut + 1..]);
        if known.contains_key(array) {
            return Some((array.to_string(), member.to_string()));
        }
        cut = array.rfind('.')?;
    }
}

/// The shape every whole array standing in `expr` has, or nothing
/// where there is none or where two disagree. What stands under a
/// reduction is left out: `sum(rs.resistor.LossPower)` is one number
/// however long the array inside it is.
fn whole_shape(expr: &Expr, known: &HashMap<&str, &Vec<i64>>) -> Vec<Vec<i64>> {
    let gather = |e: &Expr| whole_shape(e, known);
    match expr {
        Expr::Ref(name) if !name.contains('[') => known
            .get(name.as_str())
            .map(|shape| (*shape).clone())
            .or_else(|| {
                let (array, _) = member_of(name, known)?;
                Some(known[array.as_str()].clone())
            })
            .into_iter()
            .collect(),
        Expr::Call(name, _) if matches!(name.as_str(), "sum" | "max" | "min") => Vec::new(),
        Expr::Call(_, args) => args.iter().flat_map(gather).collect(),
        Expr::Neg(inner) => gather(inner),
        Expr::Bin(_, l, r) => gather(l).into_iter().chain(gather(r)).collect(),
        _ => Vec::new(),
    }
}

/// The subscripts of `expr`, where it is one element of an array whose
/// shape is known, and nothing for anything else.
fn element_read(expr: &Expr, known: &HashMap<&str, &Vec<i64>>) -> Option<Vec<i64>> {
    let Expr::Ref(name) = expr else {
        return None;
    };
    let (base, rest) = name.split_once('[')?;
    let shape = known.get(base)?;
    let at: Vec<i64> = rest
        .trim_end_matches(']')
        .split(',')
        .filter_map(|part| part.trim().parse::<i64>().ok())
        .collect();
    match at.len() == shape.len() {
        true => Some(at),
        false => None,
    }
}

/// Write every whole member slice in `expr` as the one element at
/// `at`, where the array it reads off has an element there to give.
fn per_element(expr: &Expr, known: &HashMap<&str, &Vec<i64>>, at: &[i64]) -> Expr {
    let recur = |e: &Expr| per_element(e, known, at);
    if let Expr::Ref(name) = expr {
        if !name.contains('[') {
            // The name may be an array of the same shape - a machine
            // writes `idq_ss = airGap.i_ss`, and the air gap was not
            // built when that was read - or a member read off one.
            let here = match known.get(name.as_str()) {
                Some(shape) => Some(((*shape).clone(), name.clone(), None)),
                None => member_of(name, known)
                    .map(|(array, member)| (known[array.as_str()].clone(), array, Some(member))),
            };
            if let Some((shape, array, member)) = here {
                let fits = shape.len() == at.len()
                    && shape.iter().zip(at).all(|(&size, &index)| index <= size);
                if fits {
                    let element = element_name(&array, at);
                    return Expr::Ref(match &member {
                        Some(member) => format!("{element}.{member}"),
                        None => element,
                    });
                }
            }
        }
    }
    match expr {
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        other => other.clone(),
    }
}

/// Answer every `size` still standing in the model from the shapes
/// flattening gathered.
fn settle_sizes(model: &mut Model, shapes: &[(String, Vec<i64>)]) {
    let known: HashMap<&str, &Vec<i64>> = shapes
        .iter()
        .map(|(name, shape)| (name.as_str(), shape))
        .collect();
    if known.is_empty() {
        return;
    }
    /// Every number in a value written out, in order, or `None` where
    /// something in it is not one.
    fn all_numbers(expr: &Expr) -> Option<Vec<f64>> {
        match expr {
            Expr::Number(value) => Some(vec![*value]),
            Expr::Array(items) => items.iter().try_fold(Vec::new(), |mut all, item| {
                all.extend(all_numbers(item)?);
                Some(all)
            }),
            Expr::MatrixRows(rows) => {
                rows.iter()
                    .flatten()
                    .try_fold(Vec::new(), |mut all: Vec<f64>, cell| {
                        all.extend(all_numbers(cell)?);
                        Some(all)
                    })
            }
            _ => None,
        }
    }

    fn answer(expr: &Expr, known: &HashMap<&str, &Vec<i64>>) -> Expr {
        // The largest of a column of lengths, which is how a block
        // with several outputs counts them: `nout = max([size(columns,
        // 1); size(offset, 1)])`. Once the lengths are in, that is a
        // number rather than a question about arrays.
        if let Expr::Call(name, args) = expr {
            if let ("max" | "min", [inside]) = (name.as_str(), args.as_slice()) {
                if let Some(numbers) = all_numbers(&answer(inside, known)) {
                    if let Some((first, rest)) = numbers.split_first() {
                        return Expr::Number(rest.iter().fold(
                            *first,
                            |a, b| match name.as_str() {
                                "max" => a.max(*b),
                                _ => a.min(*b),
                            },
                        ));
                    }
                }
            }
        }
        if let Expr::Call(name, args) = expr {
            if name == "size" && args.len() == 2 {
                if let (Expr::Ref(of), Expr::Number(axis)) = (&args[0], &args[1]) {
                    if let Some(length) = known
                        .get(of.as_str())
                        .and_then(|shape| shape.get(*axis as usize - 1))
                    {
                        return Expr::Number(*length as f64);
                    }
                }
            }
        }
        let recur = |e: &Expr| answer(e, known);
        match expr {
            Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
            Expr::Array(items) => Expr::Array(items.iter().map(recur).collect()),
            Expr::MatrixRows(rows) => Expr::MatrixRows(
                rows.iter()
                    .map(|row| row.iter().map(recur).collect())
                    .collect(),
            ),
            Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
            Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner))),
            Expr::Bin(op, l, r) => Expr::Bin(
                *op,
                std::sync::Arc::new(recur(l)),
                std::sync::Arc::new(recur(r)),
            ),
            Expr::Rel(op, l, r) => Expr::Rel(
                *op,
                std::sync::Arc::new(recur(l)),
                std::sync::Arc::new(recur(r)),
            ),
            Expr::And(l, r) => {
                Expr::And(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r)))
            }
            Expr::Or(l, r) => {
                Expr::Or(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r)))
            }
            Expr::If(c, a, b) => Expr::If(
                std::sync::Arc::new(recur(c)),
                std::sync::Arc::new(recur(a)),
                std::sync::Arc::new(recur(b)),
            ),
            other => other.clone(),
        }
    }
    for component in &mut model.components {
        if let Some(binding) = &component.binding {
            component.binding = Some(answer(binding, &known));
        }
    }
    for equation in model
        .equations
        .iter_mut()
        .chain(model.initial_equations.iter_mut())
    {
        equation.lhs = answer(&equation.lhs, &known);
        equation.rhs = answer(&equation.rhs, &known);
    }
    // A check is where a `size` is most often written: the table
    // blocks assert that their matrix is not empty.
    for (condition, _) in &mut model.asserts {
        *condition = answer(condition, &known);
    }
}

/// The regularisation floor of a stream mix: a port whose flow points
/// out of the node still contributes this much weight, so the mix
/// stays defined when every other flow vanishes.
const STREAM_EPS: f64 = 1e-10;

/// What `inStream` needs to know: who shares the node with a
/// connector, and what its class calls the stream and flow members.
struct StreamContext<'a> {
    /// Connector instance path -> the set it stands in as an inside
    /// connector, with the side of every member.
    parent_set: &'a HashMap<String, Vec<(String, bool)>>,
    /// Connector instance path -> every path on the same node, sorted.
    nodes: HashMap<String, Vec<String>>,
    /// (reader, other) -> whether `other` is outside in the set the two
    /// share. A port on a boundary stands in two sets on two sides.
    side_in: HashMap<(String, String), bool>,
    /// Connector instance path -> connector class name.
    connectors: &'a HashMap<String, String>,
    /// The connectors that were a class's own port: their flow enters
    /// the node where an inside connector's leaves it.
    outside: &'a [String],
    /// Class definitions, for the member prefixes.
    registry: &'a HashMap<&'a str, &'a ClassDef>,
}

/// Accumulated flat model contents.
#[derive(Default)]
struct Flat {
    components: Vec<Component>,
    /// How long every array instantiated so far is, by flat path, in
    /// the order they were instantiated. A class's own declarations
    /// are measured as it goes, so by the time an expression names
    /// `plug.pin.v` the length of `plug.pin` is here - which no table
    /// built from the class's own text could say, since `pin` belongs
    /// to another class. The order is what lets a reader take only
    /// what is new to it rather than sweeping the whole list again.
    sizes: Vec<(String, Vec<i64>)>,
    /// The instance whose equations are being gathered, by flat path.
    /// Every equation that goes in is stamped with it, which is what
    /// tells a state's own equations apart later on.
    origin: String,
    /// Connectors that were a class's own port where a `connect` named
    /// them - "outside" connectors, whose flow points into the node
    /// rather than out of it.
    outside: Vec<String>,
    transports: Vec<SpatialTransport>,
    equations: Vec<EquationItem>,
    /// How many nodes of the equations gathered so far have already
    /// been counted against the ceiling, and the running total. The
    /// cursor is what keeps the count cheap: each equation is measured
    /// once, when it is new, so the whole of flattening pays for the
    /// nodes it produced and not for the nodes it is holding.
    counted_up_to: usize,
    nodes_so_far: usize,
    when_clauses: Vec<WhenClause>,
    /// Equations of the `initial equation` sections, prefixed.
    initial_equations: Vec<EquationItem>,
    /// Assert conditions with their messages, prefixed.
    asserts: Vec<(Expr, String)>,
    /// State machine arrows, with the states named by instance path.
    transitions: Vec<Transition>,
    /// Where each machine starts.
    initial_states: Vec<String>,
    /// Graph clauses with nodes named by instance path.
    connection_graph: Vec<GraphClause>,
    /// Connector instance path -> connector class name.
    connectors: HashMap<String, String>,
    /// What a connector's declaration said about how it must be
    /// connected: `mustBeConnected` and `mayOnlyConnectOnce` of 18.8,
    /// by the port's flat path, with the message each carries.
    connect_rules: Vec<(String, Vec<Expr>)>,
    /// Connect statements with fully prefixed paths.
    connects: Vec<(String, bool, String, bool)>,
    /// Values of parameters already instantiated, by flat name: array
    /// dimensions and loop bounds are resolved against them.
    const_values: HashMap<String, f64>,
    /// The same numbers in the order they arrived, so that a class
    /// part-way through its declarations can take up what is new
    /// without walking everything it already has.
    numbers: Vec<(String, f64)>,
    /// Instance paths of components a false condition left out.
    disabled: Vec<String>,
    /// `if` equations whose condition is only known while running.
    conditional: Vec<ConditionalEquations>,
    /// Which nodes of the overconstrained graph turned out to be
    /// roots. Empty while the graph has not been drawn - which is to
    /// say, on the first pass.
    roots: HashMap<String, bool>,
    /// Which nodes `Connections.rooted` answers `true` for, drawn from
    /// the same graph by depth. Empty on the first pass with `roots`.
    rooted: HashMap<String, bool>,
    /// How many `connect` equations named each connector, as the pass
    /// before gathered them. This is what `cardinality` is answered
    /// from where the answer decides whether an equation exists at
    /// all. Empty on the first pass, along with `roots`.
    counts: HashMap<String, f64>,
    /// Whether the roots and the counts above are the pass before's
    /// rather than nothing at all. `roots` may be empty in earnest -
    /// a model with no overconstrained loop has none - so emptiness
    /// is not what says which pass this is.
    answered: bool,
    /// Whether an `if` equation was set aside because its condition
    /// asks the connections a question the first pass cannot answer.
    graph_asked: bool,
    /// What each handle to something outside Modelica was built from:
    /// the instance path of the declaration, and the constructor call
    /// with everything it was handed worked out. A table block keeps
    /// its data behind one of these, and this is where what is behind
    /// it can still be reached.
    handles: HashMap<String, Expr>,
    /// Classes already looked over for a reach into what a component
    /// keeps to itself. The answer is about the class alone, so it is
    /// worked out once however many instances of it a model holds.
    restrictions_checked: HashSet<String>,
    /// Every instance that is a class in its own right, by its path,
    /// and what that class is called. A record is not one of these:
    /// its fields are the holder's, and a count that asked otherwise
    /// would find every record short of two equations.
    instances: HashMap<String, String>,
    /// The `input` declarations of a model or block that nothing
    /// settled: not the declaration itself, and not whoever holds it.
    /// Written down here because after flattening a value that was
    /// given and a value that was never written look alike.
    unsupplied: Vec<(String, String)>,
    /// The `Integer` variables a declaration gives a value.
    whole_given: HashSet<String>,
    /// Which base classes have been merged into which instance. A
    /// diamond names one of them by two paths, and the specification
    /// says such an element is included once.
    extended: HashSet<(String, String)>,
    /// What the path that merged a base first wrote on it, for the
    /// second path to be held against.
    extended_with: HashMap<(String, String), Vec<(String, Expr)>>,
    /// Every flat name a primitive declaration has already been
    /// written out under, and the value that declaration bound to it.
    /// Two bases of one class may declare the same name in words that
    /// differ, and the flat model has one place for it; this is what
    /// says the second is a repetition. The binding is kept beside
    /// the name because a repetition that binds a different value is
    /// not a repetition at all: dropping it would answer with the
    /// first base's number and say nothing.
    declared: HashMap<String, Option<Expr>>,
    /// Every instance known to be a record, by its flat path, and
    /// what record it is. A modifier is written in the terms of the
    /// class that supplied it, so what one class knows has to still
    /// be in view while the class it hands the value to is built.
    records: HashMap<String, String>,
    /// What every `String` parameter settled so far is worth, by flat
    /// path. A modifier is written in the terms of the class above, as
    /// `terminalBox(terminalConnection = settings.terminalConnection)`
    /// is, and the class below, which has to decide a condition on the
    /// string before anything else, knows nothing of `settings`.
    texts: HashMap<String, String>,
}

/// How many `connect` equations name each connector.
fn tally(connects: &[(String, bool, String, bool)]) -> HashMap<String, f64> {
    let mut counted: HashMap<String, f64> = HashMap::new();
    for (a, _, b, _) in connects {
        for port in [a, b] {
            *counted.entry(port.clone()).or_insert(0.0) += 1.0;
        }
    }
    counted
}

impl Flat {
    /// Whether a path names a component left out by its condition, or
    /// anything inside one.
    fn is_disabled(&self, path: &str) -> bool {
        self.disabled.iter().any(|left_out| {
            // An array of components is left out by the name of the
            // array, and what a `connect` names is an element of it:
            // `filter[1].u` where the whole of `filter` is not there.
            path == left_out
                || path.starts_with(&format!("{left_out}."))
                || path.starts_with(&format!("{left_out}["))
        })
    }
}

/// An `inner` instance that `outer` declarations bind to.
#[derive(Clone)]
struct InnerInstance {
    /// Flat path of the instance (`world`).
    path: String,
    /// Qualified name of its class.
    class: String,
    /// What the declaration wrote on it.
    modifiers: Vec<(String, Expr)>,
}

/// What an instantiation inherits from the level above it.
struct Env<'a> {
    /// Modifier overrides; a dotted name targets a member of a child.
    overrides: &'a [(String, Expr)],
    /// Redeclarations of `replaceable` declarations below.
    redeclares: &'a [Redeclare],
    /// `inner` instances visible here, by declaration name.
    inners: &'a HashMap<String, InnerInstance>,
    /// A selective `extends` leaves these elements of this class out.
    broken: &'a [Deselect],
    /// Whether this instance sits inside a parameter: the fields of a
    /// `parameter` record are parameters themselves, however the
    /// record declares them, and a field left continuous turns its
    /// value into an equation the parameters cannot read.
    inside_a_parameter: bool,
    /// Shapes of the arrays named by the values in `overrides`, which
    /// are written in the terms of the class above and are not names
    /// here at all. Without them a value like `T = T_ref` looks like a
    /// scalar and spreads whole over every element it lands on.
    handed_shapes: &'a HashMap<String, Vec<i64>>,
    /// The arrays of the class above, whose names a modifier it wrote
    /// still uses even though it is read down here.
    outer_sizes: &'a HashMap<String, Vec<i64>>,
    /// The same lengths again, for measuring a flexible `:` and for
    /// nothing else.
    ///
    /// `handed_shapes` cannot serve: it is read to decide whether a
    /// value spreads over the elements of an array, and widening it so
    /// a `:` could be measured told that reader an array was longer
    /// than the declaration it lands on - twenty-one models refused
    /// for it where two were won. A length that fixes a `:` and a
    /// length that spreads a value are two questions, and one table
    /// answering both answers one of them wrongly.
    sizing_shapes: &'a HashMap<String, Vec<i64>>,
}

/// One component element about to be instantiated: the declaration, the
/// names it gets and what the level above contributed to it.
struct Site<'a> {
    /// The declaration, with its type already resolved.
    component: &'a Component,
    /// Name inside the enclosing class (`v[2]` for an array element).
    local_name: &'a str,
    /// Full instance path.
    flat_name: &'a str,
    /// Modifiers from a redeclaration, already prefixed.
    extra_modifiers: &'a [(String, Expr)],
    /// This element's own modifiers, already substituted and prefixed.
    /// On an array component each element holds its slice of an
    /// array-valued modifier that was not written `each`.
    modifiers: &'a [(String, Expr)],
    /// Redeclarations aimed at this component's own members.
    redeclares: &'a [Redeclare],
    /// The binding of this element, when the declaration bound the whole
    /// array at once: `parameter Real k[3] = {2, 4, 6}`.
    binding: Option<&'a Expr>,
    /// The start of this element, from an array-valued start attribute.
    start: Option<&'a Expr>,
    /// The `fixed` of this element, from an array-valued flag.
    fixed: Option<&'a Expr>,
    /// The connector class this was declared with, where that class is
    /// one holding a single value rather than members: `connector
    /// RealInput = input Real`. Resolving the type leaves a primitive
    /// behind and the connector-ness with it, so it is carried here.
    value_connector: Option<&'a str>,
}

/// The class-level context a component is instantiated in.
struct Level<'a> {
    /// Instance path prefix of the enclosing class.
    prefix: &'a str,
    /// How long the arrays in view are, by the name an expression
    /// written here would use: a declaration's value may ask.
    sizes: &'a HashMap<String, Vec<i64>>,
    /// The same for the class above, whose names a modifier handed
    /// down still uses. In view for reading such a value and nowhere
    /// else.
    outer_sizes: &'a HashMap<String, Vec<i64>>,
    /// The lengths that came down with the modifiers, for fixing a
    /// flexible `:` and for nothing else. Kept apart from `sizes`
    /// because that table also decides whether a value spreads over
    /// the elements of an array.
    sizing_shapes: &'a HashMap<String, Vec<i64>>,
    /// `outer` declaration name -> flat path of the `inner` instance.
    outers: &'a HashMap<String, String>,
    /// `inner` instances the components below can bind to.
    inners: &'a HashMap<String, InnerInstance>,
    /// Modifier overrides the enclosing class received.
    overrides: &'a [(String, Expr)],
    /// Parameter values of the enclosing class, by local name.
    consts: &'a HashMap<String, f64>,
    /// What the `String` parameters of this class are worth: a value
    /// worked out by a function may be handed one, and a name is
    /// nothing a body can measure.
    texts: &'a HashMap<String, String>,
    /// Imports of the enclosing class.
    imports: &'a [(String, String)],
    /// Package scope of the enclosing class.
    scope: &'a str,
    /// Whether the enclosing class is itself part of a parameter.
    inside_a_parameter: bool,
    /// The enclosing class, whose declarations a modifier may name
    /// before they have been instantiated.
    class: &'a ClassDef,
    /// The declarations it inherited, which it may name the same way.
    inherited: &'a [(Component, Option<Expr>)],
}

/// How a statement list finished: fell off the end, hit a `break`, or
/// hit a `return`. Loops consume `Break`; `Return` rides all the way
/// out of the function body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Ran to the end.
    Normal,
    /// A `break` is looking for its loop.
    Break,
    /// A `return` is looking for its function.
    Return,
}

/// The most rounds a `while` may take before the compiler assumes it
/// will never finish. Iterative algorithms converge in tens of rounds;
/// this is a backstop, not a budget.
const MAX_WHILE_ROUNDS: usize = 100_000;

/// What an expression is worth once the shapes are known: one scalar,
/// or an array of them.
///
/// Arrays live only at compile time here. A model may say `v` where `v`
/// was declared `Real v[3]`, add two arrays, take their sum - and what
/// reaches the solver is scalars, because the dimensions are constants
/// the compiler can see.
#[derive(Debug, Clone)]
enum Value {
    /// A single expression.
    Scalar(Expr),
    /// An array, given by its elements; nested for more dimensions.
    Array(Vec<Value>),
}

impl Value {
    /// The scalar inside, or an error naming what went wrong.
    fn scalar(self) -> Result<Expr, String> {
        match self {
            Value::Scalar(expr) => Ok(expr),
            Value::Array(_) => {
                let shape = self.shape();
                let mut items = Vec::new();
                self.flatten_into(&mut items);
                Err(format!(
                    "an array of shape {shape:?} is used where a scalar is expected, \
                     beginning {:?}",
                    items.first()
                ))
            }
        }
    }

    /// Every scalar of the value, in row-major order.
    fn flatten_into(&self, out: &mut Vec<Expr>) {
        match self {
            Value::Scalar(expr) => out.push(expr.clone()),
            Value::Array(items) => items.iter().for_each(|item| item.flatten_into(out)),
        }
    }

    /// The expression form of the value: a scalar as itself, an array
    /// as a literal - which is how one travels through the bindings of
    /// an algorithm.
    fn into_expr(self) -> Expr {
        match self {
            Value::Scalar(expr) => expr,
            Value::Array(items) => Expr::Array(items.into_iter().map(Value::into_expr).collect()),
        }
    }

    /// Its shape, as the length of each dimension.
    fn shape(&self) -> Vec<usize> {
        match self {
            Value::Scalar(_) => Vec::new(),
            Value::Array(items) => {
                let mut shape = vec![items.len()];
                if let Some(first) = items.first() {
                    shape.extend(first.shape());
                }
                shape
            }
        }
    }

    /// Whether two values are of the same structure, every branch of it.
    ///
    /// [`Value::shape`] reads the depth off the first element, which is
    /// right for an array - whose elements are alike by construction -
    /// and wrong for a record, whose fields are carried in the same
    /// `Array` and are not alike at all. A medium builds its state one
    /// way or another depending on how many mass fractions it was
    /// handed, and the two records differ only in the length of a field
    /// that is not the first: judged by the first field alone they read
    /// as the same shape, go on to be paired element by element, and
    /// refuse there with a message about two arrays the model never
    /// wrote. Comparing the whole structure is what tells the two apart.
    fn same_structure(&self, other: &Value) -> bool {
        if std::env::var_os("OXIDELICA_SHALLOW_BRANCH_SHAPE").is_some() {
            return self.shape() == other.shape();
        }
        match (self, other) {
            (Value::Scalar(_), Value::Scalar(_)) => true,
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same_structure(y))
            }
            _ => false,
        }
    }
}

/// Everything the array layer needs to know about the class it is
/// working in.
struct Shapes<'a> {
    /// Dimensions of every array component visible here, by name.
    sizes: &'a HashMap<String, Vec<i64>>,
    /// Values of the loop variables in scope.
    loop_vars: &'a HashMap<String, f64>,
    /// Parameter values, for subscripts and lengths.
    consts: &'a HashMap<String, f64>,
    /// Record instances in scope, by name, with the class each one is
    /// of: what tells an overloaded operator which record it is for.
    records: &'a HashMap<String, String>,
}

/// An `if` decided on a tick, written as one equation per name it
/// assigns.
///
/// Taken only where a condition reads `previous` or `firstTick` - the
/// two things that make an `if` clocked on its face - and every branch
/// assigns the same names, each once and by name on its left. Anything
/// else is left to the modes the compiler settles while running, as
/// before. `if c then x = a; else x = b; end if` and `x = if c then a
/// else b` say the same thing, and the second is an equation the
/// partitions can lift onto the clock the condition asks for.
fn merged_on_a_tick(conditional: &ConditionalEquations) -> Option<Vec<EquationItem>> {
    if !conditional.conditions.iter().any(|condition| {
        mentions_call(condition, "previous") || mentions_call(condition, "firstTick")
    }) {
        return None;
    }
    if conditional.branches.len() != conditional.conditions.len() + 1 {
        return None;
    }
    let targets = |branch: &[EquationItem]| -> Option<Vec<String>> {
        let mut names: Vec<String> = branch
            .iter()
            .map(|equation| match &equation.lhs {
                Expr::Ref(name) => Some(name.clone()),
                _ => None,
            })
            .collect::<Option<_>>()?;
        names.sort();
        let count = names.len();
        names.dedup();
        (names.len() == count).then_some(names)
    };
    let first = targets(&conditional.branches[0])?;
    for branch in &conditional.branches[1..] {
        if targets(branch)? != first {
            return None;
        }
    }
    let written = |branch: &[EquationItem], name: &str| -> Expr {
        branch
            .iter()
            .find(|equation| matches!(&equation.lhs, Expr::Ref(target) if target == name))
            .map(|equation| equation.rhs.clone())
            .expect("every branch assigns every name")
    };
    let mut merged = Vec::new();
    for name in &first {
        let last = conditional.branches.len() - 1;
        let mut value = written(&conditional.branches[last], name);
        for index in (0..last).rev() {
            value = Expr::If(
                std::sync::Arc::new(conditional.conditions[index].clone()),
                std::sync::Arc::new(written(&conditional.branches[index], name)),
                std::sync::Arc::new(value),
            );
        }
        let origin = conditional.branches[0]
            .iter()
            .find(|equation| matches!(&equation.lhs, Expr::Ref(target) if target == name))
            .map(|equation| equation.origin.clone())
            .unwrap_or_default();
        merged.push(EquationItem {
            lhs: Expr::Ref(name.clone()),
            rhs: value,
            origin,
        });
    }
    Some(merged)
}

/// An equation with a `semiLinear` on one side, rewritten so that it
/// still says something when the flow through it is zero.
///
/// `H = semiLinear(m, h_a, h_b)` is `h_a*m` one way and `h_b*m` the
/// other. At `m = 0` both branches are zero whatever the enthalpies
/// are, so the equation determines neither of them, and a stream of
/// components connected end to end leaves a chain of enthalpies that
/// nothing pins down - which is exactly what the solver reports as an
/// underdetermined loop, or, where the finite differences do not
/// cancel quite as cleanly, as a singular Jacobian. The language says
/// what the missing equation is (3.7.2.5): where the flow is zero the
/// two enthalpies are equal, since nothing is being carried and the
/// mixing has no direction to prefer.
///
/// So the equation becomes a conditional on the flow: the transport
/// equation while the flow is nonzero, and `h_a = h_b` at the moment
/// it is not. Both halves hold at once - at `m = 0` the transport
/// equation is `H = 0`, which the other side already says - so
/// nothing is lost by swapping one for the other there.
///
/// Only an equation whose whole side is the call is taken. A
/// `semiLinear` under arithmetic is a term of something larger, and
/// what the larger equation determines is not this one's to decide.
///
/// This runs after the checks rather than while the equations are
/// being written, and that is not an accident of where it was put.
/// The two branches it makes carry different dimensions - one is a
/// difference of enthalpies, the other a flow of energy - and the
/// unit layer is right to say so of anything a model writes. What is
/// written here is not a model's expression but a plan for solving
/// one, and a plan is not the thing the dimensional check is over.
fn semilinear_at_zero(equation: &EquationItem) -> Option<EquationItem> {
    if std::env::var_os("OXIDELICA_NO_SEMILINEAR_CHAIN").is_some() {
        return None;
    }
    // The call itself is gone by now: the array layer wrote it out as
    // the conditional it stands for, which is the only shape the rest
    // of the compiler ever sees. So the shape is what is matched, and
    // matched exactly - the same flow on the test and on both
    // products, the two enthalpies differing only in which branch
    // they stand on. Anything looser would catch an ordinary
    // conditional that happens to multiply by the thing it tests.
    fn transported(side: &Expr) -> Option<(&Expr, &Expr, &Expr)> {
        let Expr::If(condition, positive, negative) = side else {
            return None;
        };
        let Expr::Rel(RelOp::Ge, flow, right) = condition.as_ref() else {
            return None;
        };
        if **right != Expr::Number(0.0) {
            return None;
        }
        fn factor<'a>(branch: &'a Expr, flow: &Expr) -> Option<&'a Expr> {
            match branch {
                Expr::Bin(BinOp::Mul, enthalpy, rate) if rate.as_ref() == flow => {
                    Some(enthalpy.as_ref())
                }
                _ => None,
            }
        }
        let flow = flow.as_ref();
        Some((flow, factor(positive, flow)?, factor(negative, flow)?))
    }
    let (parts, other) = match (transported(&equation.lhs), transported(&equation.rhs)) {
        // Both sides a transport term is not the shape this is about:
        // which of the four enthalpies would be paired is a guess.
        (Some(_), Some(_)) => return None,
        (Some(parts), None) => (parts, &equation.rhs),
        (None, Some(parts)) => (parts, &equation.lhs),
        (None, None) => return None,
    };
    let (flow, positive, negative) = parts;
    // Only where both enthalpies are variables the model has left for
    // the equation to pin down. `semiLinear(u, 2, 5)` is a pair of
    // slopes written out, and both are settled already: rewriting it
    // would say `y = 2 - 5` where the meaning is `y = 0`, which is a
    // wrong number in place of a right one - the worst thing this
    // compiler can do, and the reason this is a test rather than a
    // remark. A stream's two enthalpies are plain names, and that is
    // the shape taken.
    if !matches!(positive, Expr::Ref(_)) || !matches!(negative, Expr::Ref(_)) {
        return None;
    }
    // The same name on both sides means the equation already says
    // `H = 0` at zero flow, and there is nothing missing to supply.
    if positive == negative {
        return None;
    }
    let transport = if std::ptr::eq(other, &equation.rhs) {
        equation.lhs.clone()
    } else {
        equation.rhs.clone()
    };
    Some(EquationItem {
        lhs: other.clone(),
        rhs: Expr::If(
            std::sync::Arc::new(Expr::Rel(
                RelOp::Eq,
                std::sync::Arc::new(flow.clone()),
                std::sync::Arc::new(Expr::Number(0.0)),
            )),
            // At zero flow the transported quantity is zero, and what
            // the equation is worth is carried in its place: the
            // difference of the two enthalpies, which has to vanish.
            std::sync::Arc::new(Expr::Bin(
                BinOp::Sub,
                std::sync::Arc::new(positive.clone()),
                std::sync::Arc::new(negative.clone()),
            )),
            std::sync::Arc::new(transport),
        ),
        origin: equation.origin.clone(),
    })
}

/// Two `semiLinear` equations carrying one flow through one junction,
/// joined end to end, rewritten as the language says they may be
/// (3.7.2.5): from
///
/// ```text
/// y = semiLinear(x, sa, s1);
/// y = semiLinear(x, s1, sb);
/// ```
///
/// to `y = semiLinear(x, sa, sb)` and `s1 = if x >= 0 then sa else sb`.
///
/// The quantity in the middle is what one component hands to the
/// next, and as written it appears only multiplied by the flow, so
/// its column in the Jacobian is the flow itself. A fixed ambient at
/// the end of a pipe with nothing running through it is exactly that:
/// Newton answers a residual of a hundred with a step of 1e14 on the
/// middle enthalpy, which is the exact step of an equation that has
/// stopped saying anything about the unknown it is asked for. The pair
/// as rewritten says what the middle quantity is at every flow, zero
/// included, and says the same as the written pair wherever the flow
/// is not zero.
///
/// The two equations are found through the connections between them.
/// A connection writes `a = b` and `a + b = 0`, so names are put in
/// classes with a sign, and a pair is two transport equations whose
/// transported quantities share a class with the same sign, whose
/// flows share a class with the same sign, and where the second slot
/// of one is the first slot of the other. Where a class holds three or
/// more transport equations the junction mixes streams, and which two
/// to pair would be a guess, so none is.
///
/// Returns the indices of the equations taken, which the rule for a
/// single equation at zero flow then leaves alone: the merged equation
/// is right at zero flow as it stands, and the middle one is not a
/// transport equation at all.
fn semilinear_chains(equations: &mut [EquationItem]) -> HashSet<usize> {
    let mut taken = HashSet::new();
    if std::env::var("OXIDELICA_NO_SEMILINEAR_PAIR").as_deref() == Ok("1") {
        return taken;
    }
    let mut classes = SignedClasses::default();
    for equation in equations.iter() {
        if let Some((a, b, opposite)) = signed_alias(&equation.lhs, &equation.rhs) {
            classes.join(&a, &b, opposite);
        }
    }
    let mut by_class: HashMap<String, Vec<(bool, Transport)>> = HashMap::new();
    for (index, equation) in equations.iter().enumerate() {
        if let Some(transport) = Transport::of(index, equation) {
            let (root, sign) = classes.find(&transport.carried);
            by_class.entry(root).or_default().push((sign, transport));
        }
    }
    let mut pairs: Vec<(Transport, Transport)> = Vec::new();
    for (_, mut members) in by_class {
        // A transported quantity met with both signs is a different
        // shape from the one the language describes, and is left.
        if members.len() != 2 || members[0].0 != members[1].0 {
            continue;
        }
        let (_, second) = members.pop().expect("two");
        let (_, first) = members.pop().expect("two");
        pairs.push((first, second));
    }
    pairs.sort_unstable_by_key(|(first, _)| first.index);
    for (one, two) in pairs {
        if classes.find(&one.flow) != classes.find(&two.flow) {
            continue;
        }
        let same = |a: &str, b: &str| classes.find(a) == classes.find(b);
        let (up, down) = if same(&one.negative, &two.positive) {
            (one, two)
        } else if same(&two.negative, &one.positive) {
            (two, one)
        } else {
            continue;
        };
        // `sa` and `sb` are the outer two and must be told apart from
        // the middle, or the rewrite says `s1 = s1`.
        if same(&up.positive, &down.negative) {
            continue;
        }
        let flow = Expr::Ref(up.flow.clone());
        let condition = std::sync::Arc::new(Expr::Rel(
            RelOp::Ge,
            std::sync::Arc::new(flow.clone()),
            std::sync::Arc::new(Expr::Number(0.0)),
        ));
        let carry = |h: &str| {
            std::sync::Arc::new(Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(Expr::Ref(h.to_string())),
                std::sync::Arc::new(flow.clone()),
            ))
        };
        let merged = Expr::If(
            condition.clone(),
            carry(&up.positive),
            carry(&down.negative),
        );
        let equation = &mut equations[up.index];
        if matches!(equation.lhs, Expr::If(..)) {
            equation.lhs = merged;
        } else {
            equation.rhs = merged;
        }
        let origin = equations[down.index].origin.clone();
        equations[down.index] = EquationItem {
            lhs: Expr::Ref(up.negative.clone()),
            rhs: Expr::If(
                condition,
                std::sync::Arc::new(Expr::Ref(up.positive.clone())),
                std::sync::Arc::new(Expr::Ref(down.negative.clone())),
            ),
            origin,
        };
        taken.insert(up.index);
        taken.insert(down.index);
    }
    taken
}

/// Names joined by `a = b` (same sign) and `a + b = 0` or `a = -b`
/// (opposite sign), each class remembering every member's sign
/// against its root.
#[derive(Default)]
struct SignedClasses {
    parent: HashMap<String, (String, bool)>,
}

impl SignedClasses {
    fn find(&self, name: &str) -> (String, bool) {
        let mut at = name;
        let mut flipped = false;
        while let Some((up, sign)) = self.parent.get(at) {
            flipped ^= *sign;
            at = up;
        }
        (at.to_string(), flipped)
    }

    fn join(&mut self, a: &str, b: &str, opposite: bool) {
        let (root_a, sign_a) = self.find(a);
        let (root_b, sign_b) = self.find(b);
        if root_a != root_b {
            self.parent
                .insert(root_a, (root_b, sign_a ^ sign_b ^ opposite));
        }
    }
}

/// `a = b`, `a = -b`, `a + b = 0` and `a - b = 0` as two names and
/// whether they are of opposite sign.
fn signed_alias(lhs: &Expr, rhs: &Expr) -> Option<(String, String, bool)> {
    fn name(e: &Expr) -> Option<&String> {
        match e {
            Expr::Ref(n) => Some(n),
            _ => None,
        }
    }
    fn negated(e: &Expr) -> Option<&String> {
        match e {
            Expr::Neg(inner) => name(inner),
            _ => None,
        }
    }
    let zero = |e: &Expr| *e == Expr::Number(0.0);
    match (lhs, rhs) {
        (Expr::Ref(a), Expr::Ref(b)) => Some((a.clone(), b.clone(), false)),
        (Expr::Ref(a), other) | (other, Expr::Ref(a)) if negated(other).is_some() => {
            Some((a.clone(), negated(other)?.clone(), true))
        }
        (Expr::Bin(op @ (BinOp::Add | BinOp::Sub), a, b), other)
        | (other, Expr::Bin(op @ (BinOp::Add | BinOp::Sub), a, b))
            if zero(other) =>
        {
            Some((name(a)?.clone(), name(b)?.clone(), *op == BinOp::Add))
        }
        _ => None,
    }
}

/// `y = if x >= 0 then sa * x else sb * x`, the shape `semiLinear`
/// is written out as, with every part a plain name.
struct Transport {
    index: usize,
    carried: String,
    flow: String,
    positive: String,
    negative: String,
}

impl Transport {
    fn of(index: usize, equation: &EquationItem) -> Option<Transport> {
        let (carried, side) = match (&equation.lhs, &equation.rhs) {
            (Expr::Ref(y), side @ Expr::If(..)) | (side @ Expr::If(..), Expr::Ref(y)) => (y, side),
            _ => return None,
        };
        let Expr::If(condition, positive, negative) = side else {
            return None;
        };
        let Expr::Rel(RelOp::Ge, flow, zero) = condition.as_ref() else {
            return None;
        };
        if **zero != Expr::Number(0.0) {
            return None;
        }
        let Expr::Ref(flow_name) = flow.as_ref() else {
            return None;
        };
        let factor = |branch: &Expr| match branch {
            Expr::Bin(BinOp::Mul, h, rate) if rate.as_ref() == flow.as_ref() => match h.as_ref() {
                Expr::Ref(h) => Some(h.clone()),
                _ => None,
            },
            _ => None,
        };
        let (positive, negative) = (factor(positive)?, factor(negative)?);
        if positive == negative || positive == *flow_name || negative == *flow_name {
            return None;
        }
        Some(Transport {
            index,
            carried: carried.clone(),
            flow: flow_name.clone(),
            positive,
            negative,
        })
    }
}

/// Whether an equation written anywhere in a port owner's subtree counts
/// as the owner speaking about the port. `OXIDELICA_NO_OWN_SUBTREE_SEAM`
/// keeps the old reading, where only the owner itself did.
fn own_subtree_seam() -> bool {
    std::env::var_os("OXIDELICA_NO_OWN_SUBTREE_SEAM").is_none()
}
