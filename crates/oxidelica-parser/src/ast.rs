//! AST of the M0 Modelica slice. A flat model: declarations plus equations.

/// The local name an unqualified import is filed under. `import A.B.*;`
/// gives no name to anything, so it is filed under one no identifier
/// can spell, and name resolution treats it as a place to look rather
/// than as a name of its own.
pub const WILDCARD_IMPORT: &str = "*";

/// The name a function given as an argument is carried under.
///
/// `function f(A = A, w = w)` is a function with some of its arguments
/// already given, handed to something that will call it. `function` is
/// a word of the language, so nothing a model writes can be called
/// this and be mistaken for one.
pub const PARTIAL_CALL: &str = "function";

/// How a component's value may change over time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variability {
    /// An ordinary continuous variable.
    Continuous,
    /// `parameter` — fixed for the duration of a simulation.
    Parameter,
    /// `constant`.
    Constant,
    /// `discrete` — a variable that keeps its value between events and
    /// changes only where a `when` clause assigns it.
    Discrete,
}

/// Where a component sits in the instance hierarchy.
///
/// An `inner` declaration owns a shared instance; an `outer` one is a
/// reference to the nearest enclosing `inner` of the same name and
/// creates no variables of its own (the `world` of a mechanical model).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// An ordinary declaration, visible in its own class only.
    #[default]
    Local,
    /// `inner` — owns the instance others refer to.
    Inner,
    /// `outer` — refers to an enclosing `inner` instance.
    Outer,
}

/// A `redeclare <Type> <name>(<modifiers>)` entry of a modifier list:
/// it replaces the type of a `replaceable` declaration further down.
#[derive(Debug, Clone)]
pub struct Redeclare {
    /// Name of the declaration being replaced.
    pub name: String,
    /// New type; qualified in the scope where the redeclaration is written.
    pub type_name: String,
    /// The path the new type was reached by, where that goes through a
    /// package that only inherits it: `P2.A` for the `A` of `P0`, whose
    /// constants `P2` may have given other values.
    pub through: Option<String>,
    /// Modifiers applied to the new type.
    pub modifiers: Vec<(String, Expr)>,
    /// Which of those modifiers were written `each`: on a redeclared
    /// array they reach every element whole rather than a slice apiece.
    pub each_modifiers: Vec<String>,
    /// Whether this replaces a class alias rather than a component:
    /// `redeclare package Medium = Oil` swaps what the name `Medium`
    /// stands for inside the class that declared it replaceable.
    pub class_level: bool,
    /// What a class-level redeclaration redeclares inside its target:
    /// `redeclare model Pipe = Dynamic(redeclare package Medium = Oil)`.
    /// A component-level one files them beside itself instead, under
    /// the component's own name.
    pub inside: Vec<Redeclare>,
    /// The lengths written after the name, `redeclare D a[2]`.
    pub dimensions: Vec<Expr>,
    /// The variability it was written with. A prefix it leaves out is
    /// the one the declaration had (7.3).
    pub variability: Option<Variability>,
    /// The causality it was written with, on the same terms.
    pub causality: Option<Causality>,
    /// Whether it was written `redeclare replaceable`, and so may be
    /// redeclared again from further out (7.3.3).
    pub replaceable: bool,
    /// The `constrainedby` it wrote, which is what the next replacement
    /// has to meet and what it is given (7.3.2).
    pub constraint: Option<Box<Constrained>>,
}

/// A `constrainedby` clause written on a redeclaration.
#[derive(Debug, Clone)]
pub struct Constrained {
    /// The constraining class; qualified with the redeclaration.
    pub class: String,
    /// What it gives to whatever stands there.
    pub modifiers: Vec<(String, Expr)>,
    /// Which of those were written `each`.
    pub each_modifiers: Vec<String>,
    /// What it redeclares inside whatever stands there.
    pub inside: Vec<Redeclare>,
}

/// A short class definition: `package Medium = Media.Water;` gives the
/// enclosing class a local name for another class. Marked `replaceable`
/// it is the hook the Fluid-style libraries hang their media on.
#[derive(Debug, Clone)]
pub struct ClassAlias {
    /// The local name.
    pub name: String,
    /// The class it stands for, as written; resolved where declared.
    pub target: String,
    /// Whether a redeclaration may replace the target.
    pub replaceable: bool,
    /// `redeclare package Medium = X;` in a class body: replaces the
    /// alias of a base class instead of introducing one.
    pub redeclaration: bool,
    /// The interface a replacement must extend, when given.
    pub constrained_by: Option<String>,
    /// Modifiers written on the target of the alias.
    ///
    /// `redeclare function f = g(a = 1)` is how the standard library
    /// fills in some of a function's inputs and hands the rest over -
    /// the same partial application as `function g(a = 1)`, written
    /// where a declaration goes.
    pub modifiers: Vec<(String, Expr)>,
    /// Modifiers written on the constraining class. Every replacement is
    /// given them, where it does not say otherwise itself (7.3.2).
    pub constraint_modifiers: Vec<(String, Expr)>,
    /// What the constraining class was redeclared inside, on the same
    /// terms.
    pub constraint_redeclares: Vec<Redeclare>,
    /// Redeclarations written on the target of the alias.
    pub redeclares: Vec<Redeclare>,
    /// Whether the short definition said `connector`: `connector
    /// ComplexOutput = output Complex` gives a record a name that a
    /// `connect` may join, and the record itself says nothing of that.
    pub connector: bool,
    /// `input` or `output` written before the target: `connector
    /// ComplexInput = input Complex` is a causal connector, which is
    /// what a `block` may hold.
    pub causality: Causality,
}

/// A body written outside Modelica, as the declaration wrote it.
///
/// Nothing here says who answers the call - only what is called, what
/// it is handed and where its answer goes. That is enough to say what
/// is missing when nobody answers, and it is what an implementation
/// would be given.
#[derive(Debug, Clone)]
pub struct ExternalCall {
    /// `"C"`, `"FORTRAN 77"`, `"builtin"`, or nothing where the
    /// declaration named no language.
    pub language: Option<String>,
    /// The output the answer lands in, where the declaration wrote
    /// `y = f(...)` rather than `f(...)`.
    pub answer: Option<String>,
    /// The name outside: `ModelicaStrings_length`.
    pub called: String,
    /// What it is handed, as written.
    pub arguments: Vec<Expr>,
}

/// The modifiers and the redeclarations of a `constrainedby` clause.
pub type Constraint = (Vec<(String, Expr)>, Vec<Redeclare>);

/// A component (variable) declaration.
#[derive(Debug, Clone)]
pub struct Component {
    /// Component name.
    pub name: String,
    /// Type name: `Real` or a user class (model/connector).
    pub type_name: String,
    /// Whether the component carries the `flow` prefix (connectors).
    pub flow: bool,
    /// Whether the component carries the `stream` prefix: a quantity
    /// transported by the flow, mixed by `inStream` at a connection.
    pub stream: bool,
    /// Array dimensions: `Real T[N, 3]` gives two of them. Empty for
    /// scalars; expanded into scalar components while flattening.
    pub dimensions: Vec<Expr>,
    /// `input` / `output` prefix (function arguments and results).
    pub causality: Causality,
    /// Modifiers for user-type components: `Resistor r(R = 100)`.
    pub modifiers: Vec<(String, Expr)>,
    /// Variability class of the component.
    pub variability: Variability,
    /// The `start` attribute from the modifier: `Real x(start = 1.0)`.
    pub start: Option<Expr>,
    /// Whether `start` came from the declared type rather than from
    /// the declaration or a modifier: `type Density = Real(start = 1)`
    /// gives every density a start of one whatever the model says
    /// about its pressure and temperature. The two readings are both
    /// true of the value, and only its writer tells them apart, so
    /// the writer is recorded here rather than guessed at later.
    pub start_from_type: bool,
    /// The start the package a type was reached through gives that
    /// type: `extends PartialTwoPhaseMedium(SpecificEnthalpy(start =
    /// h_default), h_default = 420e3)`. Held apart from `start`
    /// until the whole model is in, because it is the type's word
    /// and not the variable's: a variable whose own equation says
    /// what it is - `h_v = dewEnthalpy(sat)`, a vapour's enthalpy on
    /// a branch the liquid start of the type knows nothing of - is
    /// not handed it, and only the flat model knows which those are.
    pub start_given_by_package: Option<Expr>,
    /// The `fixed` attribute, where the declaration wrote a literal.
    pub fixed: Option<bool>,
    /// The `fixed` attribute where what was written is an expression
    /// rather than a literal: the fluid valves say
    /// `Av(fixed = CvData == CvTypes.Av)`, which the language allows
    /// and which says the coefficient is given where the model chose
    /// to give it and solved for where it did not. Nothing is known
    /// about the names here, so the expression is carried on the
    /// component and settled where the parameters themselves are.
    pub fixed_expr: Option<Expr>,
    /// The `unit` attribute: `Real v(unit = "V")`, or inherited from a
    /// type alias. Feeds the dimensional check; `None` is unchecked.
    pub unit: Option<String>,
    /// The `min` and `max` attributes. Modelica calls these
    /// assertions on the value, so they become run-time checks rather
    /// than anything the solver is told about.
    pub min: Option<Expr>,
    /// See [`Component::min`].
    pub max: Option<Expr>,
    /// The `nominal` attribute: the magnitude a variable is expected to
    /// take. Written on a type far more often than on a declaration -
    /// `type AbsolutePressure = Pressure(nominal = 1e5)` - and read here
    /// as where an unknown without a `start` begins, so that a block
    /// solving for a pressure does not begin at zero pascal.
    pub nominal: Option<Expr>,
    /// The `stateSelect` attribute as written: `StateSelect.prefer`.
    /// Read by index reduction, which weighs it where a tie leaves the
    /// choice of a state to demote otherwise open.
    pub state_select: Option<Expr>,
    /// Declaration binding: `parameter Real a = 1.0`.
    pub binding: Option<Expr>,
    /// Optional description string.
    pub description: Option<String>,
    /// `inner` / `outer` prefix.
    pub scope: Scope,
    /// Whether the declaration may be redeclared from above.
    pub replaceable: bool,
    /// `constrainedby Interface` — the class a redeclaration must extend.
    pub constrained_by: Option<String>,
    /// What a `constrainedby` clause writes on its class: every
    /// replacement is given that, and what the declaration wrote on its
    /// own default goes with the default (7.3.2).
    pub constraint_gives: Option<Constraint>,
    /// `if <condition>` — the component exists only when the condition,
    /// a compile-time constant, holds.
    pub condition: Option<Expr>,
    /// Redeclarations written in this component's modifier list.
    pub redeclares: Vec<Redeclare>,
    /// `redeclare` prefix: the declaration replaces an inherited
    /// `replaceable` one instead of adding a component of its own.
    pub redeclaration: bool,
    /// `final` prefix: the declaration may not be modified or
    /// redeclared from an enclosing class.
    pub is_final: bool,
    /// Whether the declaration stood in a `protected` section: it is
    /// visible inside its own class and in classes extending it, and
    /// nowhere else.
    pub protected: bool,
    /// Names of the modifiers written with `each`: on an array
    /// component, `each` spreads a value over every element rather than
    /// handing the elements the slices of it.
    pub each_modifiers: Vec<String>,
    /// The names written `final`, attributes among them, which nothing
    /// further out may modify again (7.2.6).
    pub final_modifiers: Vec<String>,
    /// What the declaration's annotation said: where a diagram puts it,
    /// which dialog group it belongs to, whether its value is worth
    /// writing down.
    pub annotations: Vec<Expr>,
    /// Whether this scalar is one element of a declaration written with
    /// dimensions: `r[2]` of `parameter Real r[3] = {0.4, 0, 0}`. The
    /// flat model holds arrays element by element and the name alone
    /// cannot be trusted to say which scalars were once a vector, so
    /// the writer that expanded the array records it here.
    pub element_of_an_array: bool,
}

/// Whether `smooth(n, x)` is kept through flattening, so that the
/// relations inside it are not taken for event indicators.
///
/// The specification lets a tool skip the events of a relation written
/// under `smooth`: the author has said the branches meet. Stripped, the
/// relation `w >= 0` of `QuadraticSpeedDependentTorque` raised 34 empty
/// events in IMC_DOL's first nanosecond, each a restart and a new
/// Jacobian. `OXIDELICA_NO_SMOOTH_EVENTLESS` strips it as before, so
/// that one binary gives both numbers.
pub fn smooth_eventless() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NO_SMOOTH_EVENTLESS").is_none())
}

/// The operator a call names, with the leading dot of a global
/// reference taken off.
///
/// `.asin(u)` is the language's own `asin` looked up from the top of
/// the tree - which is how a library that writes its own `asin` reaches
/// past it. Once nothing in the tree has answered to the name, the dot
/// has said all it had to say and the two spellings are one operator.
pub fn operator_name(name: &str) -> &str {
    name.strip_prefix('.').unwrap_or(name)
}

/// A single equation `lhs = rhs`.
#[derive(Debug, Clone)]
pub struct EquationItem {
    /// Left-hand side expression.
    pub lhs: Expr,
    /// Right-hand side expression.
    pub rhs: Expr,
    /// The instance this equation was written inside, by its flat path.
    /// Empty for one the compiler made up, and for the top-level model
    /// itself. It is what tells a state's own equations apart when what
    /// they define lives outside the state.
    pub origin: String,
}

impl EquationItem {
    /// An equation belonging to nothing in particular.
    pub fn new(lhs: Expr, rhs: Expr) -> EquationItem {
        EquationItem {
            lhs,
            rhs,
            origin: String::new(),
        }
    }
}

/// Direction of a function argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Causality {
    /// An ordinary variable.
    #[default]
    None,
    /// A function argument.
    Input,
    /// A function result.
    Output,
}

/// One branch of an `if` statement inside an algorithm.
#[derive(Debug, Clone)]
pub struct StatementBranch {
    /// The condition; `None` marks the `else` branch.
    pub condition: Option<Expr>,
    /// Statements of the branch.
    pub body: Vec<Statement>,
}

/// One statement of an algorithm section.
#[derive(Debug, Clone)]
pub enum Statement {
    /// `target := value;` — the subscripts are empty for a plain
    /// target, and hold the indices of `c[i] := value;`.
    Assign(String, Vec<Expr>, Expr),
    /// `(a, , c) := f(...);` — one function call fills several
    /// targets, `None` where an output is skipped. A target may carry
    /// subscripts, as `(v[1], info) := f(...)` does, where only part
    /// of an array is being filled.
    TupleAssign(Vec<Option<(String, Vec<Expr>)>>, Expr),
    /// `if c then … elseif … else … end if;`
    If(Vec<StatementBranch>),
    /// `for i in lo:hi loop … end for;` — the range is whatever the
    /// values are, and `None` where the loop left it to the body.
    For(String, Option<Expr>, Vec<Statement>),
    /// `while c loop … end while;` — executed at compile time, so the
    /// condition must be decidable there, each round.
    While(Expr, Vec<Statement>),
    /// `break;` — leave the innermost `for` or `while`.
    Break,
    /// `return;` — leave the function, outputs as they stand.
    Return,
    /// `when c then … elsewhen … end when;` among the statements: what
    /// it holds happens at an event and nowhere else.
    When(Vec<StatementBranch>),
    /// `assert(condition, "message");` — a check written where the
    /// statements are rather than among the equations.
    ///
    /// The message is held as it was written rather than as the text
    /// of it. A body is walked with its arguments in hand, and a
    /// message built from one of them - `assert(p >= p_sat, message)`
    /// with `message` an input - has no text at all until then. Read
    /// for its text at parse time, such a message is a `?`, which is a
    /// refusal that names nothing.
    Assert(Expr, Expr),
    /// `f(x);` — a call standing on its own. Nothing receives its
    /// outputs, so what is left of it is the checks its body makes.
    Call(String, Vec<Expr>),
}

/// The kind of a class definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    /// `model` — a component or the top-level system.
    Model,
    /// `block` — a model whose every connector is causal: what goes in
    /// and what comes out are decided by the declaration rather than
    /// by what it is connected to.
    Block,
    /// `connector` — an interface with potential and flow variables.
    Connector,
    /// `record` — a plain bundle of variables.
    Record,
    /// `function` — inputs, one output and an algorithm of assignments.
    Function,
    /// `package` — a namespace of classes.
    Package,
    /// `type` — a named alias of a primitive with attribute defaults.
    Type,
}

impl ClassKind {
    /// Whether the class is one that holds equations and may stand on
    /// its own as something to simulate.
    ///
    /// `model`, `class` and `block` differ in what they are allowed to
    /// contain rather than in what they are, so everything but the
    /// checks of those rules treats the three alike.
    pub fn is_model(self) -> bool {
        matches!(self, ClassKind::Model | ClassKind::Block)
    }
}

/// An `extends Base(mod = expr, ...);` clause.
#[derive(Debug, Clone)]
pub struct Extend {
    /// Name of the base class.
    pub base: String,
    /// Modifier overrides applied to the base.
    pub modifiers: Vec<(String, Expr)>,
    /// Those of them written `final`, which nothing further out may
    /// modify again (7.2.6).
    pub final_modifiers: Vec<String>,
    /// Redeclarations applied to the base.
    pub redeclares: Vec<Redeclare>,
    /// Whether the clause stood in a `protected` section, which keeps
    /// back everything the base brings (7.1.2).
    pub protected: bool,
    /// Selective extension: elements of the base to leave out.
    pub broken: Vec<Deselect>,
    /// Whether this is the `extends` of a class that redeclares one it
    /// inherited: `redeclare record extends SaturationProperties`
    /// defines a `SaturationProperties` that extends the one a base of
    /// the enclosing class declared. The name is the class's own, so
    /// where to look for what it extends is not where a name is
    /// usually looked for.
    pub from_base: bool,
}

/// One `break` of a selective `extends`: an element of the base that
/// the extending class leaves out.
#[derive(Debug, Clone)]
pub enum Deselect {
    /// `break f` — the component `f` and every connection to it.
    Component(String),
    /// `break connect(a, b)` — that one connection.
    Connection(String, String),
}

/// One class definition in a file.
#[derive(Debug, Clone)]
pub struct ClassDef {
    /// Model or connector.
    pub kind: ClassKind,
    /// Class name, qualified with its enclosing packages.
    pub name: String,
    /// `partial` classes are bases only: they cannot be instantiated.
    pub partial: bool,
    /// Whether a function was written `impure` (12.3).
    pub impure: bool,
    /// `encapsulated` — a class that does not see its enclosing scope:
    /// a simple name inside it is looked up in the class and its
    /// imports and nowhere further out.
    pub encapsulated: bool,
    /// Whether the class stood in a `protected` section of the class
    /// holding it: it may be named inside that class and inside the
    /// classes extending it, and nowhere else.
    pub protected: bool,
    /// Whether the class was written `replaceable` in long form. What
    /// it names may be another class by the time it is read, so it is
    /// no base for anything (7.1.4).
    pub replaceable: bool,
    /// The `constrainedby` of a short class a package may see replaced.
    pub constraint: Option<Box<Constrained>>,
    /// `expandable connector` — a bus whose members are whatever the
    /// connections to it name, rather than what it declares.
    pub expandable: bool,
    /// For `type` aliases: the primitive being named, plus attribute
    /// defaults (`type Voltage = Real(start = 0)`).
    pub alias_of: Option<(String, Vec<(String, Expr)>)>,
    /// Dimensions of a type that is an array: `type Orientation =
    /// Real[4]`. A component declared with one is that many values,
    /// and its own dimensions come first: `Orientation o[2]` is
    /// `[2, 4]`.
    pub alias_dimensions: Vec<Expr>,
    /// The attributes a type alias writes `final`, `unit` among them.
    pub alias_finals: Vec<String>,
    /// The `unit` attribute of a type alias:
    /// `type Voltage = Real(unit = "V")`.
    pub alias_unit: Option<String>,
    /// `input` or `output` written in a short class definition:
    /// `connector RealInput = input Real` is what makes a signal
    /// connector a causal one. It says nothing about the class it
    /// names and everything about what may hold it.
    pub alias_causality: Causality,
    /// Literals of an enumeration type, in declaration order. A
    /// reference `Init.SteadyState` is their 1-based position.
    pub enumeration: Vec<String>,
    /// Classes declared inside a package, by qualified name.
    pub nested: Vec<ClassDef>,
    /// Short names of the nested classes written `redeclare model
    /// extends C`: each replaces the `C` a base of this class declares.
    /// Recorded here because the nested classes leave for the registry.
    pub class_extensions: Vec<String>,
    /// Whether it was written short, `package P2 = P0(k = 2*k)`. Such a
    /// class opens no scope of its own, so the `k` on the right is the
    /// one of the class around it and never the one being given.
    pub written_short: bool,
    /// Short class definitions: local names for other classes.
    pub class_aliases: Vec<ClassAlias>,
    /// `import` clauses: (local name, qualified target).
    pub imports: Vec<(String, String)>,
    /// Optional description string.
    pub description: Option<String>,
    /// A body written outside Modelica: `external "C" ...`. The class
    /// is read so that the file holding it loads, and a call to it is
    /// refused where the call is made.
    pub external: bool,
    /// What the `external` clause named, where it named anything.
    pub external_call: Option<ExternalCall>,
    /// `external "builtin" y = asin(u);` — the function is the
    /// language's own operator of that name, spelled out so that a
    /// library can give it a place in its tree. The name is kept and a
    /// call becomes a call to the operator.
    pub builtin: Option<String>,
    /// Component declarations.
    pub components: Vec<Component>,
    /// `extends` clauses.
    pub extends: Vec<Extend>,
    /// Ordinary equations.
    pub equations: Vec<EquationItem>,
    /// Equations of the `initial equation` section: they hold at the
    /// start and decide the state the simulation begins from.
    pub initial_equations: Vec<EquationItem>,
    /// `assert(condition, "message")` checks of the equation section.
    pub asserts: Vec<(Expr, String)>,
    /// Calls written among the equations without an equals sign.
    /// Nothing receives their outputs, so what they are written for is
    /// the checks their bodies make.
    pub calls: Vec<Expr>,
    /// The arrows of a state machine declared in this class.
    pub transitions: Vec<Transition>,
    /// The state a machine starts in, from `initialState(s)`.
    pub initial_state: Option<String>,
    /// `Connections.root`, `potentialRoot` and `branch` clauses.
    pub connection_graph: Vec<GraphClause>,
    /// `for` equations, unrolled while flattening.
    pub for_equations: Vec<ForEquation>,
    /// `if` equations, resolved while flattening.
    pub if_equations: Vec<IfEquation>,
    /// Statements of an `algorithm` section: the body of a function, or
    /// a block of a model that is executed into equations.
    pub algorithm: Vec<Statement>,
    /// Statements of an `initial algorithm` section: they run once,
    /// before the simulation starts, and what they assign belongs to
    /// the initial system rather than holding throughout.
    pub initial_algorithm: Vec<Statement>,
    /// `connect(a, b);` statements. Each side is an expression so that
    /// a reference may carry subscripts (`pins[i]`, `a[2].p`) or name a
    /// whole array of connectors; flattening resolves both to instance
    /// paths.
    pub connects: Vec<(Expr, Expr)>,
    /// `when` clauses (events).
    pub when_clauses: Vec<WhenClause>,
    /// Experiment settings.
    pub experiment: Experiment,
    /// `annotation(derivative = f_der)`: the function that gives this
    /// one's derivative, so a tool need not work it out from the body.
    pub derivative: Option<String>,
    /// The inputs a `derivative(zeroDerivative = x)` names. The rule
    /// holds only where each of those does not change with time, which
    /// is how the fluid library writes a smoothing function: the
    /// regularisation width is a parameter, so the rule applies and the
    /// body - which has an `abs` in it - never has to be
    /// differentiated at all.
    pub derivative_needs_still: Vec<String>,
    /// The inputs a `derivative(noDerivative = x)` names. The rule
    /// function is handed each of those as it stands and gets no
    /// derivative beside it: the value is an auxiliary the caller
    /// worked out from the other arguments, so its rate of change is
    /// already accounted for by theirs. That is how the water library
    /// carries its property record from one call into the next.
    pub derivative_unseeded: Vec<String>,
    /// `annotation(inverse(x = f_inv(y, z)))`: which input this class
    /// can be solved for, by which function, given which arguments.
    pub inverse: Vec<(String, String, Vec<String>)>,
    /// Everything else the class annotation said, as written: the
    /// drawing of an `Icon`, a `Documentation`, a `version`. None of it
    /// changes what a run does, and all of it is what a tool around the
    /// run reads.
    pub annotations: Vec<Expr>,
}

impl ClassDef {
    /// A class with nothing in it, to be filled in field by field. The
    /// short forms - a type alias, an enumeration - are a name and one
    /// or two fields against two dozen empty ones, and this is what
    /// spares them from spelling every one of those out.
    pub fn empty() -> Self {
        ClassDef {
            kind: ClassKind::Model,
            protected: false,
            replaceable: false,
            constraint: None,
            alias_causality: Causality::None,
            name: String::new(),
            partial: false,
            impure: false,
            encapsulated: false,
            expandable: false,
            alias_of: None,
            alias_dimensions: Vec::new(),
            alias_unit: None,
            alias_finals: Vec::new(),
            enumeration: Vec::new(),
            nested: Vec::new(),
            class_extensions: Vec::new(),
            written_short: false,
            class_aliases: Vec::new(),
            imports: Vec::new(),
            description: None,
            external: false,
            external_call: None,
            builtin: None,
            components: Vec::new(),
            extends: Vec::new(),
            equations: Vec::new(),
            initial_equations: Vec::new(),
            asserts: Vec::new(),
            calls: Vec::new(),
            transitions: Vec::new(),
            initial_state: None,
            connection_graph: Vec::new(),
            for_equations: Vec::new(),
            if_equations: Vec::new(),
            algorithm: Vec::new(),
            initial_algorithm: Vec::new(),
            connects: Vec::new(),
            when_clauses: Vec::new(),
            experiment: Experiment::default(),
            derivative: None,
            derivative_needs_still: Vec::new(),
            derivative_unseeded: Vec::new(),
            inverse: Vec::new(),
            annotations: Vec::new(),
        }
    }
}

/// What a `when` clause does when its condition becomes true.
#[derive(Debug, Clone)]
pub enum WhenAction {
    /// `reinit(state, expr)` — restart integration of `state` from a
    /// new value (a bouncing ball reversing its velocity).
    Reinit(String, Expr),
    /// `terminate("message")` — end the simulation.
    Terminate(String),
    /// `x = expr` — the new value of a discrete variable. It holds that
    /// value until another event assigns it.
    Assign(String, Expr),
    /// `(a, , c) = f(...);` — one call fills several targets at the
    /// event, `None` where an output is skipped. Flattening inlines
    /// the call and hands each target its own assignment, so nothing
    /// downstream meets this form.
    TupleAssign(Vec<Option<String>>, Expr),
    /// `for i in 1:n loop k[i] = ...; end for;` inside a `when`. The
    /// loop is unrolled while flattening, the variable being a
    /// compile-time constant, and what comes out is one assignment per
    /// round - so nothing downstream meets this form either.
    Loop(ForEquation),
    /// A call on its own among the actions of a `when`: nothing takes
    /// its outputs, so what it was written for is what its body does -
    /// `Streams.close(file)` when the run ends. What the compiler can
    /// take from it is the checks the body makes; the rest of it is an
    /// effect this compiler has no way to have.
    Call(String, Vec<Expr>),
    /// `assert(c, "m")` among the actions of a `when`: the check is
    /// made when the event fires rather than at every step, which is
    /// how a model says a thing must hold at the moment it happens.
    Assert(Expr, String),
    /// `if c then x = a; else x = b; end if;` inside a `when`. What a
    /// variable is given depends on the condition, so flattening gives
    /// it one assignment whose value is the choice - and a variable a
    /// branch says nothing about keeps what it had.
    Choice(IfEquation),
}

/// One branch of a `when` clause: `when c1 then … elsewhen c2 then …`.
#[derive(Debug, Clone)]
pub struct WhenBranch {
    /// The condition; the branch fires on its false-to-true edge.
    pub condition: Expr,
    /// Actions performed when it fires.
    pub actions: Vec<WhenAction>,
}

/// One item of a `for` loop body.
#[derive(Debug, Clone)]
pub enum ForBody {
    /// An ordinary equation.
    Equation(EquationItem),
    /// A `connect` between references that may use the loop variable.
    Connect(Expr, Expr),
    /// A nested loop.
    Nested(ForEquation),
    /// `assert(condition, "message");` — one check per round, with the
    /// loop variable folded in.
    Assert(Expr, String),
    /// An `if` equation written inside the loop: the standard library
    /// gives a vessel its port equations one way or another way
    /// depending on what the vessel was told about its ports.
    Branch(IfEquation),
}

/// A `for <var> in <lo>:<hi> loop <body> end for;` clause.
#[derive(Debug, Clone)]
pub struct ForEquation {
    /// The loop variable, visible inside the body.
    pub variable: String,
    /// What the variable runs over: a range, a set, an array - anything
    /// the compiler can work out the values of. `None` where the loop
    /// left it for the body to say.
    pub range: Option<Expr>,
    /// Equations and nested loops of the body.
    pub body: Vec<ForBody>,
    /// Whether it was written in an `initial equation` section, in
    /// which case what the loop holds says where the run begins rather
    /// than what holds throughout it. Only the outermost loop says so.
    pub initial: bool,
}

/// One branch of an `if` equation.
#[derive(Debug, Clone)]
pub struct IfBranch {
    /// The condition; `None` marks the `else` branch.
    pub condition: Option<Expr>,
    /// Equations the branch contributes.
    pub equations: Vec<EquationItem>,
    /// `connect` statements the branch contributes.
    pub connects: Vec<(Expr, Expr)>,
    /// `assert(condition, "message")` checks written in the branch.
    /// They hold only while the branch is the one taken, so what
    /// flattening emits for them carries that guard.
    pub asserts: Vec<(Expr, String)>,
    /// `for` equations written in the branch. A loop unrolls into
    /// equations, so it can only be part of a branch the compiler
    /// picks: how many equations it makes is settled before the run.
    pub loops: Vec<ForEquation>,
    /// `when` clauses written in the branch. What happens at an event
    /// is part of the model rather than a value it works out, so this
    /// too can only be part of a branch the compiler picks - the
    /// standard library resets an integrator `if use_reset` that way.
    pub whens: Vec<WhenClause>,
    /// Calls standing on their own in the branch. Nothing takes their
    /// outputs, so what they are written for is what their bodies
    /// check - `Streams.error("...")` where a setting makes no sense.
    pub calls: Vec<Expr>,
    /// What the branch says about the overconstrained connection
    /// graph: a multibody body declares itself a root `if
    /// enforceStates`. The graph is drawn once, so this too can only be
    /// part of a branch the compiler picks.
    pub graph: Vec<GraphClause>,
}

/// A statement about the overconstrained connection graph.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphClause {
    /// `Connections.root(a)` — this node is a root and stays one.
    Root(String),
    /// `Connections.potentialRoot(a, priority)` — a root where one is
    /// needed; lower priority is preferred.
    PotentialRoot(String, i64),
    /// `Connections.branch(a, b)` — the two are joined in the graph
    /// whether or not they are connected in the ordinary way.
    Branch(String, String),
}

/// One arrow of a state machine: `transition(from, to, condition, …)`.
#[derive(Debug, Clone)]
pub struct Transition {
    /// The state it leaves.
    pub from: String,
    /// The state it arrives at.
    pub to: String,
    /// What has to hold for it to be taken.
    pub condition: Expr,
    /// Whether the arrival's variables go back to their start values.
    pub reset: bool,
    /// Whether the arrow is taken on this tick's condition, which is
    /// the default, or waits a tick and is taken on the one before.
    pub immediate: bool,
    /// Whether the arrow waits for the machines inside the state it
    /// leaves to have reached a state no arrow leaves.
    pub synchronize: bool,
    /// Which arrow wins when several could be taken; lower goes first.
    pub priority: i64,
}

/// An `if <cond> then … elseif … else … end if;` in an equation section.
///
/// The conditions are compile-time constants: the first branch that
/// holds contributes its equations and the others contribute nothing.
/// This is how the standard library gives a component different
/// equations depending on a structural parameter.
#[derive(Debug, Clone)]
pub struct IfEquation {
    /// Branches in source order, the `else` one last where present.
    pub branches: Vec<IfBranch>,
    /// Whether it was written in an `initial equation` section, in
    /// which case what the branch holds says where the run begins
    /// rather than what holds throughout it.
    pub initial: bool,
}

/// A `when <condition> then <actions> [elsewhen …] end when;` clause.
///
/// At an event the first branch whose condition just became true fires,
/// and the others stay silent — the priority `elsewhen` gives.
#[derive(Debug, Clone)]
pub struct WhenClause {
    /// Branches in source order.
    pub branches: Vec<WhenBranch>,
    /// The instance this clause was written inside, by its flat
    /// path. Empty for the top-level model itself and for one the
    /// compiler made up.
    pub origin: String,
}

/// Simulation settings from `annotation(experiment(...))`.
#[derive(Debug, Clone, Default)]
pub struct Experiment {
    /// `StartTime` — the time a run begins at, where a model asks for
    /// one other than zero. The force-stroke curves of the flux tubes
    /// sweep a coil from `-4` millimetres, and `time` is the position
    /// rather than a clock.
    pub start_time: Option<f64>,
    /// `StopTime` — simulation end time.
    pub stop_time: Option<f64>,
    /// `Interval` — output/integration step.
    pub interval: Option<f64>,
    /// `Tolerance` — solver tolerance (reserved for adaptive solvers).
    pub tolerance: Option<f64>,
}

/// An `if` equation whose condition only the run can decide.
///
/// Every branch holds the same number of equations, so the model is
/// square whichever one applies. Which one that is gets settled when
/// the model is compiled, and the run asks for a fresh compilation
/// when a condition flips: that way each mode is matched, torn and
/// solved as the equations of that mode, rather than as one blurred
/// residual standing for all of them.
#[derive(Debug, Clone)]
pub struct ConditionalEquations {
    /// One condition per branch except the final `else`.
    pub conditions: Vec<Expr>,
    /// The equations of each branch, scalar and in source order.
    pub branches: Vec<Vec<EquationItem>>,
}

/// One `spatialDistribution(...)`: a quantity carried along a
/// coordinate rather than held for a time.
///
/// The profile lives on ξ ∈ [0, 1] and moves with the velocity whose
/// integral is `x`. What enters at one end leaves at the other once
/// `x` has moved by one, so the memory is indexed by position rather
/// than by the clock - which is the whole difference from `delay`.
#[derive(Debug, Clone)]
pub struct SpatialTransport {
    /// Where `z(0, t)` is written.
    pub out0: String,
    /// Where `z(1, t)` is written.
    pub out1: String,
    /// What enters at ξ = 0 while the velocity is positive.
    pub in0: Expr,
    /// What enters at ξ = 1 while it is negative.
    pub in1: Expr,
    /// The integral of the velocity.
    pub x: Expr,
    /// Which way the transport is going.
    pub positive: Expr,
    /// The profile the run starts from: positions in [0, 1], sorted,
    /// with the value carried at each.
    pub initial_points: Vec<f64>,
    /// See [`SpatialTransport::initial_points`].
    pub initial_values: Vec<f64>,
}

/// A parsed flat model.
#[derive(Debug, Clone)]
pub struct Model {
    /// Model name.
    pub name: String,
    /// Optional description string after the model name.
    pub description: Option<String>,
    /// Component declarations in source order.
    pub components: Vec<Component>,
    /// Equations in source order.
    pub equations: Vec<EquationItem>,
    /// Equations that hold only at the start.
    pub initial_equations: Vec<EquationItem>,
    /// Conditions that must hold at every evaluated point, with the
    /// message reported when one does not.
    pub asserts: Vec<(Expr, String)>,
    /// `when` clauses (events).
    pub when_clauses: Vec<WhenClause>,
    /// `if` equations settled while running rather than while
    /// compiling.
    pub conditional: Vec<ConditionalEquations>,
    /// The arrows of the state machines, with the states named by
    /// their instance paths.
    pub transitions: Vec<Transition>,
    /// Every `spatialDistribution` of the model.
    pub transports: Vec<SpatialTransport>,
    /// Where each machine starts, by instance path.
    pub initial_states: Vec<String>,
    /// Graph clauses with nodes named by instance path.
    pub connection_graph: Vec<GraphClause>,
    /// Experiment settings (defaults when absent).
    pub experiment: Experiment,
    /// The functions the run has to walk for itself, because inlining
    /// them was not possible: a recursive one has no bottom to inline
    /// to, and a loop whose trip count the model decides has no length.
    /// Everything they call is here too.
    pub functions: Vec<ClassDef>,
}

/// Binary arithmetic operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `^`
    Pow,
}

impl BinOp {
    /// How the operator is written.
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
        }
    }
}

/// Relational operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelOp {
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `==`
    Eq,
    /// `<>`
    Ne,
}

impl RelOp {
    /// How the operator is written.
    pub fn text(self) -> &'static str {
        match self {
            RelOp::Lt => "<",
            RelOp::Le => "<=",
            RelOp::Gt => ">",
            RelOp::Ge => ">=",
            RelOp::Eq => "==",
            RelOp::Ne => "<>",
        }
    }
}

/// An expression tree node.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A string literal. Strings are settled before the run - there is
    /// no place for one in the numeric arrays a step works on - so a
    /// `String` that survives into the equations is refused.
    Str(String),
    /// Numeric literal.
    Number(f64),
    /// Boolean literal.
    Bool(bool),
    /// Component reference; in a flat M0 model just a name
    /// (`x`; dotted `body.m` arrives with M2).
    Ref(String),
    /// The built-in `time` variable.
    Time,
    /// A call to a function that said how to differentiate itself: what
    /// it works out to, the rule its `derivative` annotation gives, and
    /// a name standing in for each argument's own derivative.
    ///
    /// The value is what a run computes; the rule is what
    /// differentiation reaches for instead of taking the body apart.
    /// Keeping both is what lets a body the differentiator cannot read -
    /// one with `abs` in it, say - still be differentiated.
    WithDerivative(
        std::sync::Arc<Expr>,
        std::sync::Arc<Expr>,
        Vec<(String, Expr)>,
    ),
    /// Function call, including `der(x)`.
    Call(String, Vec<Expr>),
    /// Unary minus.
    Neg(std::sync::Arc<Expr>),
    /// Binary arithmetic.
    Bin(BinOp, std::sync::Arc<Expr>, std::sync::Arc<Expr>),
    /// Relational comparison.
    Rel(RelOp, std::sync::Arc<Expr>, std::sync::Arc<Expr>),
    /// Logical `and`.
    And(std::sync::Arc<Expr>, std::sync::Arc<Expr>),
    /// Logical `or`.
    Or(std::sync::Arc<Expr>, std::sync::Arc<Expr>),
    /// Logical `not`.
    Not(std::sync::Arc<Expr>),
    /// `if c then a else b` (`elseif` chains become nested `If`s).
    If(
        std::sync::Arc<Expr>,
        std::sync::Arc<Expr>,
        std::sync::Arc<Expr>,
    ),
    /// Array subscript `name[i, j]`; resolved to a scalar reference
    /// while flattening.
    Index(std::sync::Arc<Expr>, Vec<Expr>),
    /// Member of a subscripted component: `points[i].x`.
    Member(std::sync::Arc<Expr>, String),
    /// An array written out: `{1, 2, 3}`, or `{{1, 2}, {3, 4}}` for a
    /// matrix. Arrays are a compile-time shape here: flattening turns
    /// them into the scalars underneath.
    Array(Vec<Expr>),
    /// An operator written with a dot - `.*`, `./`, `.^` - which works
    /// element by element even where the plain one would not.
    Elementwise(BinOp, std::sync::Arc<Expr>, std::sync::Arc<Expr>),
    /// A range `a:b` or `a:step:b`, a vector value whose bounds are
    /// compile-time constants.
    Range(
        std::sync::Arc<Expr>,
        Option<std::sync::Arc<Expr>>,
        std::sync::Arc<Expr>,
    ),
    /// `{expr for i in range}` - an array built by iterating.
    Comprehension(std::sync::Arc<Expr>, String, std::sync::Arc<Expr>),
    /// A bare `:` as a subscript: the whole of that dimension.
    ColonSubscript,
    /// `end` inside a subscript: the length of that dimension.
    EndSubscript,
    /// `[a, b; c, d]` - rows of a matrix, elements within a row
    /// concatenated along the second dimension, rows along the first.
    MatrixRows(Vec<Vec<Expr>>),
    /// `gain = 2` inside a call's argument list; matched against the
    /// function's inputs by name when the call is inlined.
    NamedArg(String, std::sync::Arc<Expr>),
    /// `(a, , c)` on the left of an equation: targets for a function
    /// with several outputs, `None` where one is skipped.
    Tuple(Vec<Option<Expr>>),
}

impl Expr {
    /// The same expression with `f` applied to each expression it
    /// holds, one level down.
    ///
    /// Nearly every pass over an expression is one interesting case
    /// and then the same twenty lines of taking every other variant
    /// apart and putting it back together. Written out by hand in
    /// fourteen places, a variant added to `Expr` is a variant fourteen
    /// passes quietly walk past - and walking past is not an error the
    /// compiler can see. Written here once, the compiler asks for it
    /// once.
    ///
    /// A pass whose recursion is not this mechanical - one that reads
    /// the children in an order of its own, or stops at some of them -
    /// still writes what it means by hand. This takes only the
    /// machinery.
    pub fn map_children(&self, f: &mut dyn FnMut(&Expr) -> Expr) -> Expr {
        let one = |e: &Expr, f: &mut dyn FnMut(&Expr) -> Expr| std::sync::Arc::new(f(e));
        match self {
            // Nothing below them to map.
            Expr::Number(_)
            | Expr::Bool(_)
            | Expr::Str(_)
            | Expr::Ref(_)
            | Expr::Time
            | Expr::ColonSubscript
            | Expr::EndSubscript => self.clone(),
            Expr::Neg(inner) => Expr::Neg(one(inner, f)),
            Expr::Not(inner) => Expr::Not(one(inner, f)),
            Expr::Member(base, path) => Expr::Member(one(base, f), path.clone()),
            Expr::NamedArg(name, value) => Expr::NamedArg(name.clone(), one(value, f)),
            Expr::Bin(op, l, r) => Expr::Bin(*op, one(l, f), one(r, f)),
            Expr::Elementwise(op, l, r) => Expr::Elementwise(*op, one(l, f), one(r, f)),
            Expr::Rel(op, l, r) => Expr::Rel(*op, one(l, f), one(r, f)),
            Expr::And(l, r) => Expr::And(one(l, f), one(r, f)),
            Expr::Or(l, r) => Expr::Or(one(l, f), one(r, f)),
            Expr::If(c, a, b) => Expr::If(one(c, f), one(a, f), one(b, f)),
            Expr::Comprehension(body, name, over) => {
                Expr::Comprehension(one(body, f), name.clone(), one(over, f))
            }
            Expr::Range(from, step, to) => Expr::Range(
                one(from, f),
                step.as_ref().map(|step| one(step, f)),
                one(to, f),
            ),
            Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(&mut *f).collect()),
            Expr::Array(items) => Expr::Array(items.iter().map(&mut *f).collect()),
            // A tuple may leave a place empty - `(a, , c) = f(...)`
            // skips an output - and an empty place has nothing to map.
            Expr::Tuple(items) => Expr::Tuple(
                items
                    .iter()
                    .map(|item| item.as_ref().map(&mut *f))
                    .collect(),
            ),
            Expr::Index(base, subscripts) => {
                Expr::Index(one(base, f), subscripts.iter().map(&mut *f).collect())
            }
            Expr::MatrixRows(rows) => Expr::MatrixRows(
                rows.iter()
                    .map(|row| row.iter().map(&mut *f).collect())
                    .collect(),
            ),
            Expr::WithDerivative(value, rule, seeds) => Expr::WithDerivative(
                one(value, f),
                one(rule, f),
                seeds
                    .iter()
                    .map(|(name, arg)| (name.clone(), f(arg)))
                    .collect(),
            ),
        }
    }

    /// The same walk one level down, in place: for a pass that changes
    /// a few leaves of a large tree, where building every node anew is
    /// the whole of its cost.
    pub fn for_each_child_mut(&mut self, f: &mut dyn FnMut(&mut Expr)) {
        match self {
            // Nothing below them to visit.
            Expr::Number(_)
            | Expr::Bool(_)
            | Expr::Str(_)
            | Expr::Ref(_)
            | Expr::Time
            | Expr::ColonSubscript
            | Expr::EndSubscript => {}
            Expr::Neg(inner) | Expr::Not(inner) => f(std::sync::Arc::make_mut(inner)),
            Expr::Member(base, _) => f(std::sync::Arc::make_mut(base)),
            Expr::NamedArg(_, value) => f(std::sync::Arc::make_mut(value)),
            Expr::Bin(_, l, r)
            | Expr::Elementwise(_, l, r)
            | Expr::Rel(_, l, r)
            | Expr::And(l, r)
            | Expr::Or(l, r) => {
                f(std::sync::Arc::make_mut(l));
                f(std::sync::Arc::make_mut(r));
            }
            Expr::If(c, a, b) => {
                f(std::sync::Arc::make_mut(c));
                f(std::sync::Arc::make_mut(a));
                f(std::sync::Arc::make_mut(b));
            }
            Expr::Comprehension(body, _, over) => {
                f(std::sync::Arc::make_mut(body));
                f(std::sync::Arc::make_mut(over));
            }
            Expr::Range(from, step, to) => {
                f(std::sync::Arc::make_mut(from));
                if let Some(step) = step {
                    f(std::sync::Arc::make_mut(step));
                }
                f(std::sync::Arc::make_mut(to));
            }
            Expr::Call(_, items) | Expr::Array(items) => items.iter_mut().for_each(f),
            Expr::Tuple(items) => items.iter_mut().flatten().for_each(f),
            Expr::Index(base, subscripts) => {
                f(std::sync::Arc::make_mut(base));
                subscripts.iter_mut().for_each(f);
            }
            Expr::MatrixRows(rows) => rows.iter_mut().flatten().for_each(f),
            Expr::WithDerivative(value, rule, seeds) => {
                f(std::sync::Arc::make_mut(value));
                f(std::sync::Arc::make_mut(rule));
                seeds.iter_mut().for_each(|(_, arg)| f(arg));
            }
        }
    }

    /// The same, for a walk that may refuse: the first refusal is the
    /// answer, and nothing below it is asked.
    pub fn try_map_children<E>(
        &self,
        f: &mut dyn FnMut(&Expr) -> Result<Expr, E>,
    ) -> Result<Expr, E> {
        macro_rules! one {
            ($e:expr) => {
                std::sync::Arc::new(f($e)?)
            };
        }
        Ok(match self {
            // Nothing below them to map.
            Expr::Number(_)
            | Expr::Bool(_)
            | Expr::Str(_)
            | Expr::Ref(_)
            | Expr::Time
            | Expr::ColonSubscript
            | Expr::EndSubscript => self.clone(),
            Expr::Neg(inner) => Expr::Neg(one!(inner)),
            Expr::Not(inner) => Expr::Not(one!(inner)),
            Expr::Member(base, path) => Expr::Member(one!(base), path.clone()),
            Expr::NamedArg(name, value) => Expr::NamedArg(name.clone(), one!(value)),
            Expr::Bin(op, l, r) => Expr::Bin(*op, one!(l), one!(r)),
            Expr::Elementwise(op, l, r) => Expr::Elementwise(*op, one!(l), one!(r)),
            Expr::Rel(op, l, r) => Expr::Rel(*op, one!(l), one!(r)),
            Expr::And(l, r) => Expr::And(one!(l), one!(r)),
            Expr::Or(l, r) => Expr::Or(one!(l), one!(r)),
            Expr::If(c, a, b) => Expr::If(one!(c), one!(a), one!(b)),
            Expr::Comprehension(body, name, over) => {
                Expr::Comprehension(one!(body), name.clone(), one!(over))
            }
            Expr::Range(from, step, to) => Expr::Range(
                one!(from),
                match step {
                    None => None,
                    Some(step) => Some(one!(step)),
                },
                one!(to),
            ),
            Expr::Call(name, args) => Expr::Call(
                name.clone(),
                args.iter().map(&mut *f).collect::<Result<Vec<_>, E>>()?,
            ),
            Expr::Array(items) => {
                Expr::Array(items.iter().map(&mut *f).collect::<Result<Vec<_>, E>>()?)
            }
            // A tuple may leave a place empty - `(a, , c) = f(...)`
            // skips an output - and an empty place has nothing to map.
            Expr::Tuple(items) => {
                let mut mapped = Vec::with_capacity(items.len());
                for item in items {
                    mapped.push(match item {
                        None => None,
                        Some(item) => Some(f(item)?),
                    });
                }
                Expr::Tuple(mapped)
            }
            Expr::Index(base, subscripts) => Expr::Index(
                one!(base),
                subscripts
                    .iter()
                    .map(&mut *f)
                    .collect::<Result<Vec<_>, E>>()?,
            ),
            Expr::MatrixRows(rows) => {
                let mut mapped = Vec::with_capacity(rows.len());
                for row in rows {
                    mapped.push(row.iter().map(&mut *f).collect::<Result<Vec<_>, E>>()?);
                }
                Expr::MatrixRows(mapped)
            }
            Expr::WithDerivative(value, rule, seeds) => {
                Expr::WithDerivative(one!(value), one!(rule), {
                    let mut mapped = Vec::with_capacity(seeds.len());
                    for (name, arg) in seeds {
                        mapped.push((name.clone(), f(arg)?));
                    }
                    mapped
                })
            }
        })
    }

    /// If the expression is exactly `der(<name>)`, return the state name.
    pub fn as_der_of(&self) -> Option<&str> {
        if let Expr::Call(name, args) = self {
            if name == "der" && args.len() == 1 {
                if let Expr::Ref(var) = &args[0] {
                    return Some(var);
                }
            }
        }
        None
    }

    /// A compact source-like spelling of the expression.
    ///
    /// This is for a person reading a message, not for a compiler
    /// reading it back: it is close to what was written and does not
    /// promise to parse. Where a shape has no short spelling it is
    /// named rather than written out, since a message that runs to a
    /// paragraph tells nobody anything.
    pub fn describe(&self) -> String {
        match self {
            Expr::Str(text) => format!("\"{text}\""),
            Expr::Number(value) => format!("{value}"),
            Expr::Bool(value) => format!("{value}"),
            Expr::Ref(name) => name.clone(),
            Expr::Time => "time".to_string(),
            Expr::Neg(inner) => format!("-{}", inner.grouped()),
            Expr::Not(inner) => format!("not {}", inner.grouped()),
            Expr::Bin(op, a, b) => {
                format!("{} {} {}", a.grouped(), op.text(), b.grouped())
            }
            Expr::Elementwise(op, a, b) => {
                format!("{} .{} {}", a.grouped(), op.text(), b.grouped())
            }
            Expr::Rel(op, a, b) => {
                format!("{} {} {}", a.grouped(), op.text(), b.grouped())
            }
            Expr::And(a, b) => format!("{} and {}", a.grouped(), b.grouped()),
            Expr::Or(a, b) => format!("{} or {}", a.grouped(), b.grouped()),
            Expr::If(c, t, e) => format!(
                "if {} then {} else {}",
                c.describe(),
                t.describe(),
                e.describe()
            ),
            Expr::Call(name, args) => {
                let args: Vec<String> = args.iter().map(Expr::describe).collect();
                format!("{name}({})", args.join(", "))
            }
            // The rule beside a call is the compiler's own working and
            // not something anybody wrote; what was written is the
            // call, so that is what is shown.
            Expr::WithDerivative(value, ..) => value.describe(),
            Expr::Index(base, subscripts) => {
                let inside: Vec<String> = subscripts.iter().map(Expr::describe).collect();
                format!("{}[{}]", base.describe(), inside.join(", "))
            }
            Expr::Member(base, field) => format!("{}.{field}", base.describe()),
            Expr::Array(items) => {
                let items: Vec<String> = items.iter().map(Expr::describe).collect();
                format!("{{{}}}", items.join(", "))
            }
            Expr::Range(lower, step, upper) => match step {
                Some(step) => format!(
                    "{}:{}:{}",
                    lower.describe(),
                    step.describe(),
                    upper.describe()
                ),
                None => format!("{}:{}", lower.describe(), upper.describe()),
            },
            Expr::Comprehension(body, name, range) => {
                format!("{} for {name} in {}", body.describe(), range.describe())
            }
            Expr::ColonSubscript => ":".to_string(),
            Expr::EndSubscript => "end".to_string(),
            Expr::MatrixRows(rows) => {
                let rows: Vec<String> = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(Expr::describe)
                            .collect::<Vec<String>>()
                            .join(", ")
                    })
                    .collect();
                format!("[{}]", rows.join("; "))
            }
            Expr::NamedArg(name, value) => format!("{name} = {}", value.describe()),
            Expr::Tuple(targets) => {
                let targets: Vec<String> = targets
                    .iter()
                    .map(|target| match target {
                        Some(expr) => expr.describe(),
                        None => String::new(),
                    })
                    .collect();
                format!("({})", targets.join(", "))
            }
        }
    }

    /// The spelling of a part of a larger expression, in brackets
    /// where leaving them out would change what it says.
    ///
    /// Precedence is not tracked: what matters for a message is that
    /// `a - (b - c)` does not read as `a - b - c`, and bracketing every
    /// compound part says the truth at the cost of a few brackets
    /// nobody needed.
    ///
    /// A value carrying its derivative's rule is printed as the value
    /// alone, so it is grouped as the value would be. Without that the
    /// liquid term of `MoistAir.h_pTX`, `enthalpyOfWater(T) * X_liquid`
    /// with the splice inlined, was printed `a * 1 + b * (1 - 1) *
    /// X_liquid` where the run computes `(a * 1 + b * (1 - 1)) *
    /// X_liquid`, and a reader worked the wrong number out of it.
    fn grouped(&self) -> String {
        if let Expr::WithDerivative(value, ..) = self {
            return value.grouped();
        }
        let compound = matches!(
            self,
            Expr::Bin(..)
                | Expr::Elementwise(..)
                | Expr::Rel(..)
                | Expr::And(..)
                | Expr::Or(..)
                | Expr::Not(..)
                | Expr::Neg(..)
                | Expr::If(..)
                | Expr::Range(..)
                | Expr::Comprehension(..)
        );
        match compound {
            true => format!("({})", self.describe()),
            false => self.describe(),
        }
    }

    /// Whether the expression contains a `der(...)` call anywhere.
    pub fn contains_der(&self) -> bool {
        match self {
            Expr::Call(name, args) => name == "der" || args.iter().any(Expr::contains_der),
            Expr::Neg(inner) | Expr::Not(inner) => inner.contains_der(),
            Expr::Bin(_, l, r) | Expr::Rel(_, l, r) | Expr::And(l, r) | Expr::Or(l, r) => {
                l.contains_der() || r.contains_der()
            }
            Expr::If(c, t, e) => c.contains_der() || t.contains_der() || e.contains_der(),
            Expr::Index(base, subscripts) => {
                base.contains_der() || subscripts.iter().any(Expr::contains_der)
            }
            // The rule is not part of what the expression is worth, so
            // a `der` can only be in the value or in an argument.
            Expr::WithDerivative(value, _, seeds) => {
                value.contains_der() || seeds.iter().any(|(_, arg)| arg.contains_der())
            }
            Expr::Member(base, _) => base.contains_der(),
            Expr::Array(items) => items.iter().any(Expr::contains_der),
            Expr::Elementwise(_, l, r) => l.contains_der() || r.contains_der(),
            Expr::Range(a, step, b) => {
                a.contains_der()
                    || step.as_ref().is_some_and(|s| s.contains_der())
                    || b.contains_der()
            }
            Expr::Comprehension(body, _, range) => body.contains_der() || range.contains_der(),
            Expr::ColonSubscript | Expr::EndSubscript => false,
            Expr::MatrixRows(rows) => rows.iter().any(|row| row.iter().any(Expr::contains_der)),
            Expr::NamedArg(_, value) => value.contains_der(),
            Expr::Tuple(targets) => targets.iter().flatten().any(Expr::contains_der),
            _ => false,
        }
    }

    /// Collect the names of all component references in the expression.
    pub fn collect_refs<'a>(&'a self, out: &mut Vec<&'a str>) {
        self.for_each(&mut |expr| {
            if let Expr::Ref(name) = expr {
                out.push(name);
            }
        });
    }

    /// Whether the expression mentions this name anywhere.
    ///
    /// Built on the same walk as `collect_refs` and deliberately not on
    /// a match of its own, so that the two cannot come to disagree about
    /// which variants hold a name: a walk written out by hand stops at
    /// the variants it does not name, and a reader comparing this answer
    /// against that one would have no way to see it.
    ///
    /// Five places asked this question in three spellings - collect the
    /// names and call `contains`, collect them and `any` over an
    /// equality, or collect them sorted and call `contains` - and the
    /// third is the dear one, since sorting a handful of names to decide
    /// a membership is work for nothing. This answers without gathering
    /// anything at all. The walk itself is not shortened: `for_each` has
    /// no way to stop early, and giving it one is a change to the walk
    /// rather than to its reader.
    pub fn mentions(&self, name: &str) -> bool {
        let mut found = false;
        self.for_each(&mut |expr| {
            if let Expr::Ref(written) = expr {
                found |= written == name;
            }
        });
        found
    }

    /// Apply `look` to this expression and to every expression written
    /// inside it, the outermost first.
    ///
    /// What is walked is the values an expression is built from. Names
    /// that are not values - the operator a call names, the variable a
    /// comprehension counts with - are not expressions and are not
    /// visited.
    pub fn for_each<'a>(&'a self, look: &mut impl FnMut(&'a Expr)) {
        look(self);
        match self {
            Expr::Call(_, args) => args.iter().for_each(|a| a.for_each(look)),
            Expr::Neg(inner) | Expr::Not(inner) => inner.for_each(look),
            Expr::Bin(_, l, r) | Expr::Rel(_, l, r) | Expr::And(l, r) | Expr::Or(l, r) => {
                l.for_each(look);
                r.for_each(look);
            }
            Expr::If(c, t, e) => {
                c.for_each(look);
                t.for_each(look);
                e.for_each(look);
            }
            Expr::Index(base, subscripts) => {
                base.for_each(look);
                subscripts.iter().for_each(|s| s.for_each(look));
            }
            // What the call reads is in its value and its arguments;
            // the rule names the same variables and, besides those, only
            // the compiler's own stand-ins for their derivatives.
            Expr::WithDerivative(value, _, seeds) => {
                value.for_each(look);
                seeds.iter().for_each(|(_, arg)| arg.for_each(look));
            }
            Expr::Member(base, _) => base.for_each(look),
            Expr::Array(items) => items.iter().for_each(|item| item.for_each(look)),
            Expr::Elementwise(_, l, r) => {
                l.for_each(look);
                r.for_each(look);
            }
            Expr::Range(a, step, b) => {
                a.for_each(look);
                if let Some(step) = step {
                    step.for_each(look);
                }
                b.for_each(look);
            }
            Expr::Comprehension(body, _, range) => {
                body.for_each(look);
                range.for_each(look);
            }
            Expr::MatrixRows(rows) => rows
                .iter()
                .for_each(|row| row.iter().for_each(|item| item.for_each(look))),
            Expr::NamedArg(_, value) => value.for_each(look),
            Expr::Tuple(targets) => targets
                .iter()
                .flatten()
                .for_each(|target| target.for_each(look)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.into())
    }

    fn der(name: &str) -> Expr {
        Expr::Call("der".into(), vec![r(name)])
    }

    /// `mentions` is asserted against `collect_refs` rather than against
    /// a list written by hand, because the two answers must agree and
    /// agreement is the only property worth pinning: a walk written out
    /// by hand stops at the variants it does not name, and a `mentions`
    /// that grew its own match would answer differently about a
    /// subscript or a matrix row with nothing to say so.
    ///
    /// The expression is built from the awkward variants on purpose - a
    /// call, an index with a name in its subscript, a matrix row, a
    /// range - so that the agreement is tested where a hand-written walk
    /// would be likeliest to part company.
    #[test]
    fn mentioning_a_name_agrees_with_gathering_the_names() {
        let a = |e: Expr| std::sync::Arc::new(e);
        let expr = Expr::Bin(
            BinOp::Add,
            a(Expr::Index(
                a(r("table")),
                vec![r("row"), Expr::Number(2.0)],
            )),
            a(Expr::MatrixRows(vec![
                vec![der("phi"), r("omega")],
                vec![Expr::Range(a(r("first")), None, a(r("last")))],
            ])),
        );
        let mut gathered = Vec::new();
        expr.collect_refs(&mut gathered);
        assert!(
            !gathered.is_empty(),
            "the expression must hold names, or the agreement is vacuous"
        );
        for name in [
            "table", "row", "phi", "omega", "first", "last", "der", "stranger", "",
        ] {
            assert_eq!(
                expr.mentions(name),
                gathered.contains(&name),
                "the two answers part company over {name:?}"
            );
        }
    }

    #[test]
    fn every_shape_of_expression_can_be_spelled() {
        let x = || std::sync::Arc::new(r("x"));
        let one = || std::sync::Arc::new(Expr::Number(1.0));

        assert_eq!(Expr::Str("hi".into()).describe(), "\"hi\"");
        assert_eq!(Expr::Number(1.5).describe(), "1.5");
        assert_eq!(Expr::Bool(true).describe(), "true");
        assert_eq!(r("x").describe(), "x");
        assert_eq!(Expr::Time.describe(), "time");
        assert_eq!(Expr::Neg(one()).describe(), "-1");
        assert_eq!(Expr::Not(x()).describe(), "not x");

        let spell = |op: BinOp| Expr::Bin(op, x(), one()).describe();
        assert_eq!(spell(BinOp::Add), "x + 1");
        assert_eq!(spell(BinOp::Sub), "x - 1");
        assert_eq!(spell(BinOp::Mul), "x * 1");
        assert_eq!(spell(BinOp::Div), "x / 1");
        assert_eq!(spell(BinOp::Pow), "x ^ 1");
        assert_eq!(
            Expr::Elementwise(BinOp::Mul, x(), one()).describe(),
            "x .* 1"
        );

        let spell = |op: RelOp| Expr::Rel(op, x(), one()).describe();
        assert_eq!(spell(RelOp::Lt), "x < 1");
        assert_eq!(spell(RelOp::Le), "x <= 1");
        assert_eq!(spell(RelOp::Gt), "x > 1");
        assert_eq!(spell(RelOp::Ge), "x >= 1");
        assert_eq!(spell(RelOp::Eq), "x == 1");
        assert_eq!(spell(RelOp::Ne), "x <> 1");

        assert_eq!(
            Expr::And(
                std::sync::Arc::new(Expr::Bool(true)),
                std::sync::Arc::new(Expr::Or(x(), std::sync::Arc::new(Expr::Not(x()))))
            )
            .describe(),
            "true and (x or (not x))"
        );
        assert_eq!(
            Expr::If(
                x(),
                std::sync::Arc::new(Expr::Time),
                std::sync::Arc::new(Expr::Neg(one()))
            )
            .describe(),
            "if x then time else -1"
        );
        assert_eq!(
            Expr::Call("f".into(), vec![(*x()).clone(), (*one()).clone()]).describe(),
            "f(x, 1)"
        );
        // The rule beside a call is not shown: nobody wrote it.
        assert_eq!(Expr::WithDerivative(x(), one(), Vec::new()).describe(), "x");
        // And it is grouped as what is shown: a sum carrying its rule,
        // multiplied, keeps its brackets.
        let sum = std::sync::Arc::new(Expr::Bin(BinOp::Add, x(), one()));
        assert_eq!(
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(Expr::WithDerivative(sum, one(), Vec::new())),
                x()
            )
            .describe(),
            "(x + 1) * x"
        );

        assert_eq!(
            Expr::Index(x(), vec![(*one()).clone(), Expr::ColonSubscript]).describe(),
            "x[1, :]"
        );
        assert_eq!(Expr::Member(x(), "y".into()).describe(), "x.y");
        assert_eq!(
            Expr::Array(vec![(*x()).clone(), (*one()).clone()]).describe(),
            "{x, 1}"
        );
        assert_eq!(Expr::Range(one(), None, x()).describe(), "1:x");
        assert_eq!(Expr::Range(one(), Some(one()), x()).describe(), "1:1:x");
        assert_eq!(
            Expr::Comprehension(
                x(),
                "i".into(),
                std::sync::Arc::new(Expr::Range(one(), None, x()))
            )
            .describe(),
            "x for i in 1:x"
        );
        assert_eq!(Expr::ColonSubscript.describe(), ":");
        assert_eq!(Expr::EndSubscript.describe(), "end");
        assert_eq!(
            Expr::MatrixRows(vec![
                vec![(*one()).clone(), (*x()).clone()],
                vec![(*x()).clone()]
            ])
            .describe(),
            "[1, x; x]"
        );
        assert_eq!(Expr::NamedArg("k".into(), one()).describe(), "k = 1");
        assert_eq!(
            Expr::Tuple(vec![Some((*x()).clone()), None, Some((*one()).clone())]).describe(),
            "(x, , 1)"
        );
    }

    #[test]
    fn a_spelling_does_not_regroup_what_it_spells() {
        let a = || std::sync::Arc::new(r("a"));
        let b = || std::sync::Arc::new(r("b"));
        let c = || std::sync::Arc::new(r("c"));
        // The whole reason for the brackets: without them this reads
        // as `a - b - c`, which is a different number.
        assert_eq!(
            Expr::Bin(
                BinOp::Sub,
                a(),
                std::sync::Arc::new(Expr::Bin(BinOp::Sub, b(), c()))
            )
            .describe(),
            "a - (b - c)"
        );
        // A part that cannot be misread keeps its brackets off.
        assert_eq!(
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(Expr::Member(a(), "x".into())),
                std::sync::Arc::new(Expr::Call("f".into(), vec![(*b()).clone()]))
            )
            .describe(),
            "a.x * f(b)"
        );
    }

    #[test]
    fn as_der_of_only_matches_exact_shape() {
        assert_eq!(der("x").as_der_of(), Some("x"));
        // Two-argument der, der of an expression and non-der do not match.
        assert_eq!(
            Expr::Call("der".into(), vec![r("x"), r("y")]).as_der_of(),
            None
        );
        assert_eq!(
            Expr::Call("der".into(), vec![Expr::Number(1.0)]).as_der_of(),
            None
        );
        assert_eq!(Expr::Call("sin".into(), vec![r("x")]).as_der_of(), None);
        assert_eq!(r("x").as_der_of(), None);
    }

    #[test]
    fn contains_der_walks_every_variant() {
        let deep = Expr::If(
            std::sync::Arc::new(Expr::Rel(
                RelOp::Lt,
                std::sync::Arc::new(r("a")),
                std::sync::Arc::new(Expr::Number(0.0)),
            )),
            std::sync::Arc::new(Expr::And(
                std::sync::Arc::new(Expr::Bool(true)),
                std::sync::Arc::new(Expr::Not(std::sync::Arc::new(r("b")))),
            )),
            std::sync::Arc::new(Expr::Or(
                std::sync::Arc::new(Expr::Neg(std::sync::Arc::new(der("x")))),
                std::sync::Arc::new(Expr::Time),
            )),
        );
        assert!(deep.contains_der());
        assert!(!r("x").contains_der());
        assert!(!Expr::Time.contains_der());

        // The array forms carry it too, wherever it hides in them.
        let hides_in = |expr: Expr| expr.contains_der();
        assert!(hides_in(Expr::Index(
            std::sync::Arc::new(r("v")),
            vec![Expr::Number(1.0), der("i")]
        )));
        assert!(hides_in(Expr::Member(
            std::sync::Arc::new(der("p")),
            "x".into()
        )));
        assert!(hides_in(Expr::Array(vec![Expr::Number(0.0), der("x")])));
        assert!(hides_in(Expr::Elementwise(
            BinOp::Mul,
            std::sync::Arc::new(r("a")),
            std::sync::Arc::new(der("x"))
        )));
        assert!(hides_in(Expr::Range(
            std::sync::Arc::new(Expr::Number(1.0)),
            Some(std::sync::Arc::new(der("s"))),
            std::sync::Arc::new(Expr::Number(9.0))
        )));
        assert!(hides_in(Expr::Range(
            std::sync::Arc::new(Expr::Number(1.0)),
            None,
            std::sync::Arc::new(der("n"))
        )));
        assert!(hides_in(Expr::Comprehension(
            std::sync::Arc::new(der("x")),
            "i".into(),
            std::sync::Arc::new(Expr::Number(3.0))
        )));
        assert!(hides_in(Expr::MatrixRows(vec![
            vec![Expr::Number(1.0)],
            vec![der("x")]
        ])));
        assert!(hides_in(Expr::NamedArg(
            "k".into(),
            std::sync::Arc::new(der("x"))
        )));
        assert!(hides_in(Expr::Tuple(vec![None, Some(der("x"))])));
        // And where it does not hide, they say so.
        assert!(!Expr::ColonSubscript.contains_der());
        assert!(!Expr::EndSubscript.contains_der());
        assert!(!Expr::Array(vec![Expr::Number(1.0)]).contains_der());
        assert!(!Expr::Tuple(vec![None]).contains_der());
    }

    #[test]
    fn collect_refs_walks_every_variant() {
        let deep = Expr::If(
            std::sync::Arc::new(Expr::Rel(
                RelOp::Ge,
                std::sync::Arc::new(r("a")),
                std::sync::Arc::new(Expr::Number(1.0)),
            )),
            std::sync::Arc::new(Expr::Bin(
                BinOp::Add,
                std::sync::Arc::new(Expr::Not(std::sync::Arc::new(r("b")))),
                std::sync::Arc::new(Expr::Call("sin".into(), vec![r("c")])),
            )),
            std::sync::Arc::new(Expr::Neg(std::sync::Arc::new(Expr::Bool(false)))),
        );
        let mut refs = Vec::new();
        deep.collect_refs(&mut refs);
        assert_eq!(refs, vec!["a", "b", "c"]);

        // Every array form hands its pieces over in turn.
        let named = |expr: Expr| {
            let mut refs = Vec::new();
            expr.collect_refs(&mut refs);
            refs.join(",")
        };
        assert_eq!(
            named(Expr::Index(
                std::sync::Arc::new(r("v")),
                vec![r("i"), Expr::ColonSubscript]
            )),
            "v,i"
        );
        assert_eq!(
            named(Expr::Member(std::sync::Arc::new(r("p")), "x".into())),
            "p"
        );
        assert_eq!(named(Expr::Array(vec![r("a"), r("b")])), "a,b");
        assert_eq!(
            named(Expr::Elementwise(
                BinOp::Div,
                std::sync::Arc::new(r("a")),
                std::sync::Arc::new(r("b"))
            )),
            "a,b"
        );
        assert_eq!(
            named(Expr::Range(
                std::sync::Arc::new(r("lo")),
                Some(std::sync::Arc::new(r("step"))),
                std::sync::Arc::new(r("hi"))
            )),
            "lo,step,hi"
        );
        assert_eq!(
            named(Expr::Range(
                std::sync::Arc::new(r("lo")),
                None,
                std::sync::Arc::new(r("hi"))
            )),
            "lo,hi"
        );
        assert_eq!(
            named(Expr::Comprehension(
                std::sync::Arc::new(r("body")),
                "i".into(),
                std::sync::Arc::new(r("range"))
            )),
            "body,range"
        );
        assert_eq!(
            named(Expr::MatrixRows(vec![vec![r("a"), r("b")], vec![r("c")]])),
            "a,b,c"
        );
        assert_eq!(
            named(Expr::NamedArg("k".into(), std::sync::Arc::new(r("v")))),
            "v"
        );
        assert_eq!(
            named(Expr::Tuple(vec![Some(r("p")), None, Some(r("q"))])),
            "p,q"
        );
        assert_eq!(named(Expr::EndSubscript), "");
    }
}
