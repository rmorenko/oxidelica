//! Clocked partitions and the state machines that run on them.

use super::*;

/// The largest counter, factor or resolution a clock expression may
/// name. Nothing real needs more, and the bound keeps the exact
/// arithmetic below working in numbers it can hold.
const MAX_FACTOR: i64 = 1_000_000;

/// An exact fraction, in lowest terms with a positive denominator.
///
/// Clock arithmetic is fractions of an interval, and it has to be
/// exact. A clock super-sampled by three and sub-sampled by three again
/// is the clock it started from; two partitions that tick together have
/// to agree to the last bit about when. Seconds computed along the way
/// would not: `0.1 / 3 * 3` is not `0.1`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Ratio {
    num: i64,
    den: i64,
}

impl Ratio {
    const ZERO: Ratio = Ratio { num: 0, den: 1 };
    const ONE: Ratio = Ratio { num: 1, den: 1 };

    /// A fraction reduced to lowest terms, refusing one too large to
    /// hold. The multiplication is done wide so that only the reduced
    /// answer has to fit.
    fn new(num: i128, den: i128) -> Result<Ratio, String> {
        let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
        let divisor = gcd(num, den).max(1);
        match (i64::try_from(num / divisor), i64::try_from(den / divisor)) {
            (Ok(num), Ok(den)) => Ok(Ratio { num, den }),
            _ => Err(
                "the sampling factors of this model multiply out to a number \
                      too large to keep exactly"
                    .to_string(),
            ),
        }
    }

    fn whole(value: i64) -> Ratio {
        Ratio { num: value, den: 1 }
    }

    fn times(self, other: Ratio) -> Result<Ratio, String> {
        Ratio::new(
            i128::from(self.num) * i128::from(other.num),
            i128::from(self.den) * i128::from(other.den),
        )
    }

    fn plus(self, other: Ratio) -> Result<Ratio, String> {
        Ratio::new(
            i128::from(self.num) * i128::from(other.den)
                + i128::from(other.num) * i128::from(self.den),
            i128::from(self.den) * i128::from(other.den),
        )
    }

    fn negated(self) -> Ratio {
        Ratio {
            num: -self.num,
            den: self.den,
        }
    }

    fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    fn is_negative(self) -> bool {
        self.num < 0
    }

    /// Whether this is a whole multiple of `step`, which is not zero.
    fn is_multiple_of(self, step: Ratio) -> bool {
        let num = i128::from(self.num) * i128::from(step.den);
        let den = i128::from(self.den) * i128::from(step.num);
        num % den == 0
    }

    /// The largest fraction both are whole multiples of: `2/3` and `1/2`
    /// are both counted in sixths. Neither is zero.
    fn common_step(self, other: Ratio) -> Result<Ratio, String> {
        let den = i128::from(self.den) * i128::from(other.den);
        let num = gcd(
            i128::from(self.num) * i128::from(other.den),
            i128::from(other.num) * i128::from(self.den),
        );
        Ratio::new(num, den)
    }
}

/// Greatest common divisor, for keeping a fraction in lowest terms.
fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A way of stepping a differential equation from one tick to the next,
/// and the tableau that says how.
///
/// Only the explicit methods are here. An implicit one asks for the
/// derivative at the point being solved for, which means solving an
/// equation at every tick, and the tick is a list of assignments rather
/// than a system - the same wall chapter 11 runs into. The
/// specification asks a tool to spell the methods it does support the
/// way it spells them here, not to support them all.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Solver {
    pub(super) name: &'static str,
    /// What each stage adds to the state before working out its slope,
    /// in multiples of the step; one row per stage.
    pub(super) weights: &'static [&'static [f64]],
    /// How the stages are mixed into the step that is taken.
    pub(super) mix: &'static [f64],
}

/// The explicit methods of 16.8, under the names the specification
/// gives them.
const SOLVERS: [Solver; 3] = [
    Solver {
        name: "ExplicitEuler",
        weights: &[&[]],
        mix: &[1.0],
    },
    Solver {
        name: "ExplicitMidPoint2",
        weights: &[&[], &[0.5]],
        mix: &[0.0, 1.0],
    },
    Solver {
        name: "ExplicitRungeKutta4",
        weights: &[&[], &[0.5], &[0.0, 0.5], &[0.0, 0.0, 1.0]],
        mix: &[1.0 / 6.0, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0],
    },
];

/// The methods the specification names that ask for the derivative at
/// the point being solved for.
const IMPLICIT: [&str; 2] = ["ImplicitEuler", "ImplicitTrapezoid"];

/// What a clock's ticks are counted from.
/// Which constructor minted a root clock. Two roots with a period in
/// seconds are the same clock only where this agrees: ticking alike is
/// not being alike. Roots said as exact fractions share a base instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BaseId(usize);

#[derive(Clone, Debug)]
pub(super) enum Root {
    /// A fixed interval in seconds: `Clock(0.1)` or `Clock(1, 10)`.
    ///
    /// The number beside the period is which constructor minted this
    /// root. A period said in seconds is a float, and two floats that
    /// agree are not one clock: `Clock(0.1)` written twice is two clocks
    /// that tick together.
    ///
    /// The fraction is there where the model said the interval as one.
    /// `Clock(1, 10)` and `Clock(1, 5)` are counted exactly from the same
    /// start, so clocks said that way stand on one base clock whoever
    /// wrote them, and are compared by the reduced fraction of a second
    /// they come to (16.3, 16.7.5) - see [`ClockSpec::in_seconds`].
    Every(f64, BaseId, Option<Ratio>),
    /// The rising edge of a condition: `Clock(b, startInterval)`. The
    /// number is what `interval` answers at the first tick, there being
    /// no earlier tick to measure back to.
    When(Expr, f64, BaseId),
    /// A clock the model has left for the compiler to work out:
    /// `Clock()`, or a `subSample` with no factor. It is not a clock
    /// yet - it is a place where one has to turn up.
    Waiting {
        /// The clock this one is sampled from, where there is one.
        /// `Clock()` has none: nothing at all is known about it.
        base: Option<usize>,
        /// Whether the missing factor makes it faster or slower.
        faster: bool,
        /// What the interval found for it must be a whole number of
        /// parts of: `Clock(0, 5)` says one over five. `Clock()` says
        /// nothing about it and leaves this at zero.
        resolution: i64,
    },
}

/// A clock as the compiler keeps it: a root, and this clock's ticks as
/// exact fractions of the root's.
///
/// Every clock in a model is some root clock sub-sampled, super-sampled
/// and shifted, so that is what is stored - the root, the interval as a
/// fraction of the root's, and how far the first tick sits past it.
#[derive(Clone, Debug)]
pub(super) struct ClockSpec {
    pub(super) root: Root,
    /// The interval between ticks, as a fraction of the root's.
    rate: Ratio,
    /// How far the first tick sits past the root's first, counted in
    /// root intervals.
    shift: Ratio,
    /// How a differential equation on this clock is stepped from one
    /// tick to the next. Without one, this clock carries no derivatives
    /// and a `der` on it is the mistake it has always been.
    pub(super) solver: Option<Solver>,
}

impl ClockSpec {
    /// A root clock of its own, ticking every `period` seconds.
    fn every(period: f64, base: BaseId) -> ClockSpec {
        ClockSpec {
            root: Root::Every(period, base, None),
            rate: Ratio::ONE,
            shift: Ratio::ZERO,
            solver: None,
        }
    }

    /// A clock whose interval the model said as a fraction of a second.
    fn every_exactly(counter: i64, resolution: i64, base: BaseId) -> Result<ClockSpec, String> {
        let exact = match exact_clocks_share_a_base() {
            true => Some(Ratio::new(i128::from(counter), i128::from(resolution))?),
            false => None,
        };
        Ok(ClockSpec {
            root: Root::Every(counter as f64 / resolution as f64, base, exact),
            rate: Ratio::ONE,
            shift: Ratio::ZERO,
            solver: None,
        })
    }

    /// The interval and the first tick as exact fractions of a second,
    /// for a clock whose root was said as one. Nothing for any other,
    /// and nothing where the fraction is too large to hold: such a
    /// clock is told apart by its constructor, as it was before.
    fn in_seconds(&self) -> Option<(Ratio, Ratio)> {
        let Root::Every(_, _, Some(period)) = self.root else {
            return None;
        };
        Some((
            period.times(self.rate).ok()?,
            period.times(self.shift).ok()?,
        ))
    }

    /// A clock ticking whenever a condition rises.
    fn when(condition: Expr, start_interval: f64, base: BaseId) -> ClockSpec {
        ClockSpec {
            root: Root::When(condition, start_interval, base),
            rate: Ratio::ONE,
            shift: Ratio::ZERO,
            solver: None,
        }
    }

    /// The interval between two ticks, in seconds, when it is a number
    /// the compiler knows. An event clock's is not: it is however long
    /// the run takes to raise the condition again.
    pub(super) fn interval(&self) -> Option<f64> {
        match &self.root {
            Root::Every(period, ..) => Some(period * self.rate.value()),
            Root::When(..) | Root::Waiting { .. } => None,
        }
    }

    /// When the first tick falls, in seconds past the start.
    pub(super) fn first(&self) -> Option<f64> {
        match &self.root {
            Root::Every(period, ..) => Some(period * self.shift.value()),
            Root::When(..) | Root::Waiting { .. } => None,
        }
    }

    /// How many ticks of the root make one of this clock. An event
    /// clock sub-sampled by three fires on every third rising edge.
    pub(super) fn every_nth(&self) -> i64 {
        self.rate.num
    }

    /// How many rising edges of an event clock's root pass before its
    /// first tick: a `shiftSample` by whole intervals, counted in the
    /// root's edges. Zero for a periodic clock, whose shift is in when
    /// its first tick falls instead.
    pub(super) fn edges_skipped(&self) -> i64 {
        match self.root {
            Root::When(..) if self.shift.den == 1 => self.shift.num,
            _ => 0,
        }
    }

    /// How to name this clock in a message.
    pub(super) fn describe(&self) -> String {
        match (&self.root, self.interval()) {
            (_, Some(interval)) => format!("every {interval}"),
            (Root::Waiting { .. }, _) => "at a rate nothing has said yet".to_string(),
            _ => "on an event".to_string(),
        }
    }

    /// Whether this is a place where a clock has to turn up rather than
    /// a clock.
    pub(super) fn waiting(&self) -> Option<(Option<usize>, bool, i64)> {
        match self.root {
            Root::Waiting {
                base,
                faster,
                resolution,
            } => Some((base, faster, resolution)),
            _ => None,
        }
    }

    /// Whether two clocks are the same clock.
    ///
    /// Clocks said as fractions of a second stand on one base, so they
    /// are compared by the reduced fractions: `Clock(1, 5)` and
    /// `Clock(1, 10)` sub-sampled by two are one clock spelled two ways.
    /// Any other periodic clock is the same only as one sampled the same
    /// way from the same constructor.
    pub(super) fn same(&self, other: &ClockSpec) -> bool {
        let roots = match (&self.root, &other.root) {
            // One base sampled one way. The fraction is exact and the
            // id is a number, so identity leaves the floats entirely -
            // they keep the one job they are right for, which is the
            // `sample(first, interval)` a partition is emitted with.
            (Root::Every(_, mine, _), Root::Every(_, theirs, _)) => {
                (mine == theirs && self.rate == other.rate && self.shift == other.shift)
                    || self
                        .in_seconds()
                        .is_some_and(|exact| other.in_seconds() == Some(exact))
            }
            // No two conditions can be told to rise together except by
            // being the same condition, counted the same way.
            (Root::When(mine, start, base), Root::When(theirs, other_start, other_base)) => {
                base == other_base
                    && mine == theirs
                    && start.to_bits() == other_start.to_bits()
                    && self.rate == other.rate
                    && self.shift == other.shift
            }
            // A clock still waiting to be worked out is not the same as
            // anything, itself included: two places where a clock has
            // to turn up may want different clocks.
            _ => false,
        };
        roots && self.solver == other.solver
    }

    /// Whether some tick of this clock may fall at the same instant as
    /// some tick of the other.
    ///
    /// Only two clocks sampled from one periodic root, or two said as
    /// fractions of a second, can be told apart for certain: their ticks
    /// sit at `shift + k * rate` of one unit, the root's interval or the
    /// second, and two such grids meet only where the shifts differ by a
    /// whole number of the step both rates are counted in. A `backSample`
    /// behind a `shiftSample` of four thirds lands back on the root,
    /// while the shifted clock sits a third of an interval off it for
    /// ever. Anything else - two roots, a condition, a clock still to be
    /// worked out - may tick together, which is the answer that asks
    /// for an order rather than the one that drops it.
    pub(super) fn may_tick_with(&self, other: &ClockSpec) -> bool {
        let grids = match (&self.root, &other.root) {
            (Root::Every(_, mine, _), Root::Every(_, theirs, _)) if mine == theirs => {
                Some(((self.rate, self.shift), (other.rate, other.shift)))
            }
            _ => self.in_seconds().zip(other.in_seconds()),
        };
        let Some(((rate, shift), (other_rate, other_shift))) = grids else {
            return true;
        };
        match (
            shift.plus(other_shift.negated()),
            rate.common_step(other_rate),
        ) {
            (Ok(apart), Ok(step)) if step.num != 0 => apart.is_multiple_of(step),
            _ => true,
        }
    }

    /// The same clock ticking `factor` times more slowly, its first
    /// tick still where this one's is.
    fn sub_sampled(&self, factor: i64) -> Result<ClockSpec, String> {
        Ok(ClockSpec {
            rate: self.rate.times(Ratio::whole(factor))?,
            ..self.clone()
        })
    }

    /// The same clock ticking `factor` times faster, the interval split
    /// into that many equal parts.
    ///
    /// There is nothing to split on an event clock: the specification
    /// forbids super-sampling one, because no compiler can say when the
    /// condition will rise next, let alone a third of the way there.
    fn super_sampled(&self, factor: i64) -> Result<ClockSpec, String> {
        self.periodic_only("superSample")?;
        Ok(ClockSpec {
            rate: self.rate.times(Ratio::new(1, i128::from(factor))?)?,
            ..self.clone()
        })
    }

    /// The same clock with every tick moved `counter / resolution` of an
    /// interval later, or earlier when `back`.
    fn shifted(&self, counter: i64, resolution: i64, back: bool) -> Result<ClockSpec, String> {
        // A shift is a fraction of an interval, and `shiftSample` is
        // written in the specification as a `superSample` followed by a
        // `subSample` - so it is out of reach for the same reason. Except
        // where the fraction is whole: shifted by whole intervals, an
        // event clock is the same clock with its first ticks skipped,
        // and a counter of rising edges says which those are without
        // knowing when any edge falls. `FractionalDelay` of the clocked
        // library is written with `resolution = 1` for exactly this.
        let counted = matches!(self.root, Root::When(..))
            && resolution != 0
            && counter % resolution == 0
            && event_shift_open();
        if !counted {
            self.periodic_only(if back { "backSample" } else { "shiftSample" })?;
        }
        let step = self
            .rate
            .times(Ratio::new(i128::from(counter), i128::from(resolution))?)?;
        let shift = self.shift.plus(if back { step.negated() } else { step })?;
        if shift.is_negative() {
            return Err(
                "`backSample` would put the first tick before the start of the run, \
                        which only a `shiftSample` of at least as much can make room for"
                    .to_string(),
            );
        }
        Ok(ClockSpec {
            shift,
            ..self.clone()
        })
    }

    /// Refuse an operator that only means something on a clock whose
    /// ticks are known in advance.
    fn periodic_only(&self, operator: &str) -> Result<(), String> {
        match self.root {
            Root::Every(..) => Ok(()),
            Root::When(..) => Err(format!(
                "`{operator}` asks where a tick falls between two others, and an event \
                 clock has no answer - only `subSample`, which counts them, applies to one"
            )),
            Root::Waiting { .. } => Err(format!(
                "`{operator}` is asked of a clock that is itself still to be worked out, \
                 and one unknown cannot be measured against another"
            )),
        }
    }
}

/// Every clock a model needs, the derived ones included.
///
/// A clock is referred to by its place in this table rather than by
/// name, because most of them have no name: `subSample(u, 2)` puts the
/// equation it sits in on a clock the model never declared.
#[derive(Default)]
pub(super) struct Clocks {
    specs: Vec<ClockSpec>,
    pub(super) named: HashMap<String, usize>,
    /// How many root clocks have been minted. Every constructor gets
    /// its own; derivation clones the root and rides the id for free.
    bases: usize,
}

impl Clocks {
    /// The next base identity, for a constructor that is minting a
    /// root rather than deriving from one.
    pub(super) fn mint(&mut self) -> BaseId {
        self.bases += 1;
        BaseId(self.bases)
    }
}

impl Clocks {
    /// Where a clock sits in the table, putting it there if it is new.
    pub(super) fn intern(&mut self, spec: ClockSpec) -> usize {
        match self.specs.iter().position(|known| known.same(&spec)) {
            Some(index) => index,
            None => {
                self.specs.push(spec);
                self.specs.len() - 1
            }
        }
    }

    /// A place where a clock has to turn up, which is never the same
    /// place twice - so it goes in without being looked for.
    pub(super) fn waiting(&mut self, base: Option<usize>, faster: bool, resolution: i64) -> usize {
        self.specs.push(ClockSpec {
            root: Root::Waiting {
                base,
                faster,
                resolution,
            },
            rate: Ratio::ONE,
            shift: Ratio::ZERO,
            solver: None,
        });
        self.specs.len() - 1
    }

    /// Put a clock where a place waiting for one was, so that everything
    /// pointing at that place sees the clock at once.
    pub(super) fn settle(&mut self, index: usize, spec: ClockSpec) {
        self.specs[index] = spec;
    }

    /// The first entry of the table saying the same thing as this one.
    ///
    /// A place waiting for a clock keeps its own row, and settling it
    /// writes the clock it found into that row rather than pointing at
    /// the row the clock already had - so the same clock can sit in
    /// the table twice. A partition is one row, so what a variable is
    /// put on is the earliest row saying it.
    pub(super) fn canonical(&self, index: usize) -> usize {
        match self
            .specs
            .iter()
            .position(|known| known.same(&self.specs[index]))
        {
            Some(first) => first,
            None => index,
        }
    }

    pub(super) fn spec(&self, index: usize) -> &ClockSpec {
        &self.specs[index]
    }

    pub(super) fn by_name(&self, name: &str) -> Option<usize> {
        self.named.get(name).copied()
    }

    /// The one clock a model declared, when it declared exactly one.
    pub(super) fn only_named(&self) -> Option<usize> {
        match self.named.len() {
            1 => self.named.values().next().copied(),
            _ => None,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.named.len()
    }
}

/// The names a sub-clock conversion goes by, and whether it takes a
/// resolution alongside its counter.
const SUB_CLOCK: [(&str, bool); 4] = [
    ("subSample", false),
    ("superSample", false),
    ("shiftSample", true),
    ("backSample", true),
];

/// An evaluable whole number an operator was given, within the bounds
/// the exact arithmetic can hold.
pub(super) fn whole_argument(
    expr: &Expr,
    parameters: &HashMap<String, f64>,
    what: &str,
    least: i64,
) -> Result<i64, String> {
    let Some(value) = const_eval(expr, parameters) else {
        return Err(format!(
            "the {what} of a clock operator has to be a number the compiler can work out"
        ));
    };
    if value.fract() != 0.0 || value < least as f64 || value > MAX_FACTOR as f64 {
        return Err(format!(
            "the {what} of a clock operator has to be a whole number \
             between {least} and {MAX_FACTOR}, not {value}"
        ));
    }
    Ok(value as i64)
}

/// The clock an expression stands for, when it stands for one: a
/// constructor, the name of a clock already worked out, or a sub-clock
/// conversion of either.
pub(super) fn clock_expr(
    expr: &Expr,
    clocks: &mut Clocks,
    parameters: &HashMap<String, f64>,
) -> Result<Option<usize>, String> {
    let Expr::Call(name, args) = expr else {
        return Ok(match expr {
            Expr::Ref(name) => clocks.by_name(name),
            _ => None,
        });
    };
    match (name.as_str(), args.len()) {
        // `Clock(0.1)` says its interval in seconds.
        // `Clock()` says only that there is a clock here, and leaves
        // working out which to whatever else the model says.
        ("Clock", 0) => Ok(Some(clocks.waiting(None, false, 0))),
        ("Clock", 1) => Ok(Some(match const_eval(&args[0], parameters) {
            // A nought here is the fraction form with the denominator
            // left out, which is one - not an interval of no time.
            Some(0.0) => clocks.waiting(None, false, 1),
            Some(interval) => {
                let base = clocks.mint();
                clocks.intern(ClockSpec::every(interval, base))
            }
            None => {
                let base = clocks.mint();
                clocks.intern(ClockSpec::when(args[0].clone(), 0.0, base))
            }
        })),
        // `Clock(c, "ExplicitEuler")` is the clock `c` again, with a way
        // of stepping a differential equation across its ticks.
        ("Clock", 2) if matches!(&args[1], Expr::Str(_)) => {
            let Expr::Str(method) = &args[1] else {
                unreachable!("the guard just checked it")
            };
            let Some(base) = clock_expr(&args[0], clocks, parameters)? else {
                return Ok(None);
            };
            let Some(solver) = SOLVERS.iter().find(|known| known.name == method) else {
                let worked = SOLVERS
                    .iter()
                    .map(|known| known.name)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(if IMPLICIT.contains(&method.as_str()) {
                    format!(
                        "`{method}` asks for the derivative at the point it is solving for, \
                         so every tick becomes an equation to solve rather than a value to \
                         work out, and a tick here is a list of assignments - the explicit \
                         methods are {worked}"
                    )
                } else if method == "External" {
                    format!(
                        "`External` leaves the method to whatever is running the model, and \
                         this one has nothing to leave it to - name a method instead: {worked}"
                    )
                } else {
                    format!(
                        "`{method}` is not a solver method the specification names; \
                         this compiler works {worked}"
                    )
                });
            };
            let stepped = ClockSpec {
                solver: Some(*solver),
                ..clocks.spec(base).clone()
            };
            Ok(Some(clocks.intern(stepped)))
        }
        ("Clock", 2) => Ok(Some(match const_eval(&args[0], parameters) {
            // `Clock(1, 10)` says the interval as a fraction, which is
            // how a model asks for a rate no decimal writes exactly -
            // and `Clock(0, 10)` says the numerator is for the compiler
            // to find.
            Some(_) => {
                let counter = whole_argument(&args[0], parameters, "interval counter", 0)?;
                let resolution = whole_argument(&args[1], parameters, "resolution", 1)?;
                match counter {
                    0 => clocks.waiting(None, false, resolution),
                    _ => {
                        let base = clocks.mint();
                        clocks.intern(ClockSpec::every_exactly(counter, resolution, base)?)
                    }
                }
            }
            None => {
                let Some(start) = const_eval(&args[1], parameters) else {
                    return Err("the start interval of an event clock has to be a number \
                                the compiler can work out"
                        .to_string());
                };
                let base = clocks.mint();
                clocks.intern(ClockSpec::when(args[0].clone(), start, base))
            }
        })),
        _ => {
            let Some((_, takes_resolution)) =
                SUB_CLOCK.iter().find(|(known, _)| known == name).copied()
            else {
                return Ok(None);
            };
            let Some(base) = clock_expr(&args[0], clocks, parameters)? else {
                return Ok(None);
            };
            Ok(Some(derive(
                clocks,
                base,
                name,
                &args[1..],
                takes_resolution,
                parameters,
            )?))
        }
    }
}

/// One sub-clock conversion applied to a clock.
pub(super) fn derive(
    clocks: &mut Clocks,
    base: usize,
    operator: &str,
    args: &[Expr],
    takes_resolution: bool,
    parameters: &HashMap<String, f64>,
) -> Result<usize, String> {
    let shifting = operator == "shiftSample" || operator == "backSample";
    // Zero means different things either side of that line, and both
    // are allowed: no shift at all, or a sampling factor the model is
    // leaving to the compiler - which is what leaving it out means too.
    let counter = match args.first() {
        Some(given) => whole_argument(given, parameters, "factor", 0)?,
        None => 0,
    };
    let resolution = match (takes_resolution, args.get(1)) {
        (true, Some(given)) => whole_argument(given, parameters, "resolution", 1)?,
        _ => 1,
    };
    if !shifting && counter == 0 {
        return Ok(clocks.waiting(Some(base), operator == "superSample", 1));
    }
    let spec = clocks.spec(base).clone();
    let derived = match operator {
        "subSample" => spec.sub_sampled(counter),
        "superSample" => spec.super_sampled(counter),
        "shiftSample" => spec.shifted(counter, resolution, false),
        "backSample" => spec.shifted(counter, resolution, true),
        _ => unreachable!("the caller matched the name against the same table"),
    }?;
    Ok(clocks.intern(derived))
}

/// Every clock an expression puts its equation on.
///
/// A base-clock conversion is where a clock stops: what `hold` gives
/// back is continuous however clocked its argument was, and what
/// `sample` reads was continuous before it. A sub-clock conversion is
/// where one clock becomes another - the equation lands on the derived
/// clock, not on the one its argument was written on.
pub(super) fn clocks_touched(
    expr: &Expr,
    clocks: &mut Clocks,
    clock_of: &HashMap<String, usize>,
    parameters: &HashMap<String, f64>,
    found: &mut Vec<usize>,
) -> Result<(), String> {
    let recur = |e: &Expr, clocks: &mut Clocks, found: &mut Vec<usize>| {
        clocks_touched(e, clocks, clock_of, parameters, found)
    };
    match expr {
        // Where a clock stops, and where one is deliberately not
        // inferred: neither says anything about this equation.
        Expr::Call(name, _) if name == "hold" || name == "noClock" => Ok(()),
        // `sample(u, c)` names its clock and reads something that has
        // none; `interval(c)` names one and reads nothing.
        Expr::Call(name, args) if name == "sample" && args.len() == 2 => {
            if let Some(clock) = clock_expr(&args[1], clocks, parameters)? {
                found.push(clock);
            }
            Ok(())
        }
        // `sample(u)` with no clock named is a place where one has to
        // turn up: what it reads is continuous, so nothing under it
        // says which, and the answer comes from the rest of the
        // equation - the clock of what the sample is given to.
        Expr::Call(name, args) if name == "sample" && args.len() == 1 => {
            found.push(clocks.waiting(None, false, 0));
            Ok(())
        }
        Expr::Call(name, args) if name == "interval" && args.len() == 1 => {
            match clock_expr(&args[0], clocks, parameters)? {
                Some(clock) => {
                    found.push(clock);
                    Ok(())
                }
                None => recur(&args[0], clocks, found),
            }
        }
        Expr::Call(name, args)
            if SUB_CLOCK.iter().any(|(known, _)| known == name) && !args.is_empty() =>
        {
            let takes_resolution = SUB_CLOCK
                .iter()
                .find(|(known, _)| known == name)
                .map(|(_, takes)| *takes)
                .expect("the guard just found it");
            // The argument may be a clock outright - `subSample(c, 2)`
            // in a declaration - or a value carrying one of its own.
            let bases = match clock_expr(&args[0], clocks, parameters)? {
                Some(clock) => vec![clock],
                None => {
                    let mut inner = Vec::new();
                    recur(&args[0], clocks, &mut inner)?;
                    inner
                }
            };
            for base in bases {
                found.push(derive(
                    clocks,
                    base,
                    name,
                    &args[1..],
                    takes_resolution,
                    parameters,
                )?);
            }
            Ok(())
        }
        Expr::Ref(name) => {
            if let Some(clock) = clock_of.get(name) {
                found.push(*clock);
            }
            Ok(())
        }
        Expr::Call(_, args) => args.iter().try_for_each(|arg| recur(arg, clocks, found)),
        Expr::Neg(inner) | Expr::Not(inner) => recur(inner, clocks, found),
        Expr::Bin(_, l, r)
        | Expr::Rel(_, l, r)
        | Expr::And(l, r)
        | Expr::Or(l, r)
        | Expr::Elementwise(_, l, r) => {
            recur(l, clocks, found)?;
            recur(r, clocks, found)
        }
        Expr::If(c, a, b) => {
            recur(c, clocks, found)?;
            recur(a, clocks, found)?;
            recur(b, clocks, found)
        }
        _ => Ok(()),
    }
}

/// The one clock an equation is on, refusing an equation that reaches
/// across two.
///
/// A variable belongs to exactly one clock, so an equation naming two
/// without a conversion between them is not an equation this language
/// has a meaning for.
/// How a variable pulled between two clocks is refused.
///
/// The two are named in a settled order rather than the order they
/// were come across in: the same model has to draw the same refusal
/// whichever way round its equations were written.
pub(super) fn two_clocks_at_once(name: &str, one: &ClockSpec, other: &ClockSpec) -> String {
    let (first, second) = {
        let (a, b) = (one.describe(), other.describe());
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    };
    format!(
        "`{name}` is written on two clocks at once, one ticking {first} and one ticking \
         {second} - a value belongs to one clock, and crossing between them asks for \
         `subSample`, `superSample` or `hold`"
    )
}

pub(super) fn one_clock(
    found: &[usize],
    clocks: &mut Clocks,
    target: &str,
) -> Result<Option<usize>, String> {
    // A place waiting for a clock takes whichever the equation also
    // names, which is the whole of the inference: an equation is on one
    // clock, so where it names a known one beside a place waiting for
    // one, the known one is the answer.
    let settled: Vec<usize> = found
        .iter()
        .copied()
        .filter(|clock| clocks.spec(*clock).waiting().is_none())
        .collect();
    let Some(first) = settled
        .first()
        .copied()
        .map(|clock| clocks.canonical(clock))
    else {
        return Ok(None);
    };
    if let Some(other) = settled
        .iter()
        .copied()
        .find(|clock| !clocks.spec(*clock).same(clocks.spec(first)))
    {
        return Err(two_clocks_at_once(
            target,
            clocks.spec(first),
            clocks.spec(other),
        ));
    }
    let pending: Vec<usize> = found
        .iter()
        .copied()
        .filter(|clock| clocks.spec(*clock).waiting().is_some())
        .collect();
    for waiting in pending {
        work_out(waiting, first, clocks, target)?;
    }
    Ok(Some(first))
}

/// Put a clock where one was waiting, given what the same equation says
/// it has to tick along with.
///
/// A bare `Clock()` simply becomes that clock. A `subSample` with no
/// factor has to find the factor: the answer is however many of the
/// base's ticks make one of the wanted clock's, and it counts only if
/// sampling by it really does give that clock back.
pub(super) fn work_out(
    waiting: usize,
    wanted: usize,
    clocks: &mut Clocks,
    target: &str,
) -> Result<(), String> {
    let (base, faster, resolution) = clocks
        .spec(waiting)
        .waiting()
        .expect("the caller filtered for one");
    let Some(base) = base else {
        let found = clocks.spec(wanted).clone();
        // `Clock(0, 5)` leaves the numerator to the compiler but keeps
        // the denominator, so whatever turns up has to be a whole
        // number of fifths. A bare `Clock()` said no denominator and
        // takes whatever it meets.
        if let Some(interval) = found.interval() {
            if resolution > 0 && (interval * resolution as f64).fract() != 0.0 {
                return Err(format!(
                    "`{target}` puts a clock ticking every {interval} where the model asked \
                     for one counted in parts of one over {resolution}"
                ));
            }
        }
        clocks.settle(waiting, found);
        return Ok(());
    };
    let operator = if faster { "superSample" } else { "subSample" };
    let from = clocks.spec(base).clone();
    let goal = clocks.spec(wanted).clone();
    let (Some(theirs), Some(mine)) = (from.interval(), goal.interval()) else {
        return Err(format!(
            "the factor of the `{operator}` in `{target}` is left for the compiler to find, \
             and a clock ticking on an event gives it nothing to count"
        ));
    };
    let ratio = if faster { theirs / mine } else { mine / theirs };
    let nowhere = || {
        format!(
            "the factor of the `{operator}` in `{target}` is left for the compiler to find, \
             and no whole number is it: sampling {} to tick {} would take a factor of {ratio}",
            from.describe(),
            goal.describe()
        )
    };
    if !(1.0..=MAX_FACTOR as f64).contains(&ratio) {
        return Err(nowhere());
    }
    let rounded = ratio.round();
    let candidate = if faster {
        from.super_sampled(rounded as i64)?
    } else {
        from.sub_sampled(rounded as i64)?
    };
    // Working the answer back out is the test, not the division: the
    // factor has to give this clock exactly, and a ratio that only
    // rounds to a whole number gives a different clock.
    if !candidate.same(&goal) {
        // A whole factor that still does not give the clock wanted is
        // not a factor missing, and saying "no whole number" while
        // naming one sent a reader after the arithmetic. What differs
        // is where the first tick falls, how a derivative is stepped,
        // or - for a period said in seconds - the base clock itself.
        if candidate.interval() == goal.interval() {
            let why = if candidate.first() != goal.first() {
                "the first ticks of the two sides fall at different instants"
            } else if candidate.solver != goal.solver {
                "the two sides do not step a derivative by the same solver method"
            } else {
                "the two sides stand on different base clocks"
            };
            return Err(format!(
                "the factor of the `{operator}` in `{target}` is left for the compiler to find, \
                 and {rounded} gives the interval but not the clock: {why}, and a clock is one \
                 clock only when it is one base sampled the same way"
            ));
        }
        return Err(nowhere());
    }
    clocks.settle(waiting, candidate);
    Ok(())
}

/// Put the partitions in an order where one that reads another's
/// variables comes after it.
///
/// Two clocks may tick at the same instant, and at that instant the
/// `when` clauses fire in the order they were written, each once. A
/// partition placed before the one defining what it reads would take
/// the value from the tick before - which is not what `subSample` and
/// `superSample` mean.
///
/// Two clocks that never tick at one instant owe each other no order:
/// whichever fires reads what the other last left, and there is no
/// instant at which the other could have gone first. `backSample`
/// behind a `shiftSample` reads the shifted clock from a clock a third
/// of an interval off it, and the shifted clock reads back again - a
/// circle on paper, and none at any instant of the run.
pub(super) fn in_partition_order(
    lifted: &HashMap<usize, Vec<(String, Expr)>>,
    clocks_of: &Clocks,
) -> Result<Vec<usize>, String> {
    let apart_is_honoured = std::env::var_os("OXIDELICA_ORDER_CLOCKS_NEVER_TOGETHER").is_none();
    let mut clocks: Vec<usize> = lifted.keys().copied().collect();
    clocks.sort_unstable();
    let mut placed: Vec<usize> = Vec::new();
    while placed.len() < clocks.len() {
        let next = clocks.iter().copied().find(|clock| {
            if placed.contains(clock) {
                return false;
            }
            let mut named = Vec::new();
            for (_, value) in &lifted[clock] {
                collect_immediate_refs(value, &mut named);
            }
            !clocks.iter().any(|other| {
                other != clock
                    && !placed.contains(other)
                    && (!apart_is_honoured
                        || clocks_of.spec(*clock).may_tick_with(clocks_of.spec(*other)))
                    && lifted[other]
                        .iter()
                        .any(|(target, _)| named.contains(&target.as_str()))
            })
        });
        match next {
            Some(clock) => placed.push(clock),
            None => {
                return Err(
                    "the partitions of this model read each other's values within one tick, \
                     which leaves no order to compute them in - one of the crossings has to \
                     go through `previous`"
                        .to_string(),
                )
            }
        }
    }
    Ok(placed)
}

/// What an equation defines, and whether it defines its rate of change
/// rather than its value.
pub(super) fn assigned_by(equation: &EquationItem) -> Option<(String, bool)> {
    match &equation.lhs {
        Expr::Ref(name) => Some((name.clone(), false)),
        Expr::Call(name, args) if name == "der" && args.len() == 1 => match &args[0] {
            Expr::Ref(inner) => Some((inner.clone(), true)),
            _ => None,
        },
        _ => None,
    }
}

/// The value a partition worked out at the tick before.
pub(super) fn pre_of(name: &str) -> Expr {
    Expr::Call("pre".to_string(), vec![Expr::Ref(name.to_string())])
}

pub(super) fn add(left: Expr, right: Expr) -> Expr {
    Expr::Bin(
        BinOp::Add,
        std::sync::Arc::new(left),
        std::sync::Arc::new(right),
    )
}

pub(super) fn mul(left: Expr, right: Expr) -> Expr {
    Expr::Bin(
        BinOp::Mul,
        std::sync::Arc::new(left),
        std::sync::Arc::new(right),
    )
}

/// Read a slope somewhere other than where the tick left the state:
/// wherever the expression names one, hand it the stage's guess
/// instead. That is the whole of an explicit method. What reaches back
/// to an earlier tick is left where it is - a guess about this step
/// says nothing about that one.
pub(super) fn at_the_stage(expr: &Expr, guesses: &HashMap<String, Expr>) -> Expr {
    let recur = |e: &Expr| at_the_stage(e, guesses);
    match expr {
        Expr::Call(name, _) if name == "pre" => expr.clone(),
        Expr::Ref(name) => match guesses.get(name) {
            Some(guess) => guess.clone(),
            None => expr.clone(),
        },
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Elementwise(op, l, r) => Expr::Elementwise(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Rel(op, l, r) => Expr::Rel(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::And(l, r) => Expr::And(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::Or(l, r) => Expr::Or(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::If(c, a, b) => Expr::If(
            std::sync::Arc::new(recur(c)),
            std::sync::Arc::new(recur(a)),
            std::sync::Arc::new(recur(b)),
        ),
        _ => expr.clone(),
    }
}

/// One step of an explicit method, written as assignments on the tick.
///
/// `der(x) = f` says nothing about how to get from one tick to the
/// next; the solver method the clock carries does. A tick does two
/// things: it takes the step the slopes worked out at the tick before
/// call for, and then works out the slopes where that step has left it,
/// for the tick after. That is 16.8's `x[i] = x[i-1] + h * xdot[i-1]`
/// with the stages of an explicit Runge-Kutta in place of the one
/// slope, and it makes the first tick leave the state at its start
/// value, there being no earlier slope to step on.
///
/// The stages are kept in variables of their own rather than written
/// out where they are used: a four-stage method whose stages quoted
/// each other would carry four nested copies of every slope.
pub(super) fn one_step(
    solver: Solver,
    clock: usize,
    states: &[(String, Expr)],
    step: &Expr,
) -> Vec<(String, Expr)> {
    let stage_name = |stage: usize, which: usize| format!("$slope{stage}_{clock}_{which}");
    // The step first: what it lands on is where the slopes are read.
    let mut actions: Vec<(String, Expr)> = states
        .iter()
        .enumerate()
        .map(|(which, (name, _))| {
            let taken = solver
                .mix
                .iter()
                .enumerate()
                .filter(|(_, weight)| **weight != 0.0)
                .fold(pre_of(name), |so_far, (stage, weight)| {
                    add(
                        so_far,
                        mul(
                            mul(step.clone(), Expr::Number(*weight)),
                            pre_of(&stage_name(stage, which)),
                        ),
                    )
                });
            (name.clone(), taken)
        })
        .collect();
    for (stage, weights) in solver.weights.iter().enumerate() {
        // Where this stage thinks each state will have got to: where
        // the tick left it, plus what the earlier stages suggest.
        let guesses: HashMap<String, Expr> = states
            .iter()
            .enumerate()
            .map(|(which, (name, _))| {
                let guess = weights
                    .iter()
                    .enumerate()
                    .filter(|(_, weight)| **weight != 0.0)
                    .fold(Expr::Ref(name.clone()), |so_far, (earlier, weight)| {
                        add(
                            so_far,
                            mul(
                                mul(step.clone(), Expr::Number(*weight)),
                                Expr::Ref(stage_name(earlier, which)),
                            ),
                        )
                    });
                (name.clone(), guess)
            })
            .collect();
        for (which, (_, slope)) in states.iter().enumerate() {
            actions.push((stage_name(stage, which), at_the_stage(slope, &guesses)));
        }
    }
    actions
}

/// The variable a partition counts its own ticks in.
pub(super) fn counter_name(clock: usize) -> String {
    format!("$tick{clock}")
}

/// The variable an event partition remembers the time of its last tick
/// in, so that `interval` has something to measure back to.
pub(super) fn last_tick_name(clock: usize) -> String {
    format!("$last{clock}")
}

/// What a bookkeeping variable held at the tick before, plus a step.
pub(super) fn after(name: &str, step: Expr) -> Expr {
    Expr::Bin(
        BinOp::Add,
        std::sync::Arc::new(Expr::Call(
            "pre".to_string(),
            vec![Expr::Ref(name.to_string())],
        )),
        std::sync::Arc::new(step),
    )
}

/// How long an event clock's last interval was: the time now less the
/// time of the tick before. There is no tick before the first, which
/// is what the start interval of the constructor answers for.
pub(super) fn elapsed_since_last_tick(spec: &ClockSpec, clock: usize) -> Expr {
    let Root::When(_, start_interval, _) = &spec.root else {
        unreachable!("a periodic clock answers with the interval it was declared with")
    };
    Expr::If(
        std::sync::Arc::new(Expr::Rel(
            crate::ast::RelOp::Lt,
            std::sync::Arc::new(Expr::Ref(counter_name(clock))),
            std::sync::Arc::new(Expr::Number(1.5)),
        )),
        std::sync::Arc::new(Expr::Number(*start_interval)),
        std::sync::Arc::new(Expr::Bin(
            BinOp::Sub,
            std::sync::Arc::new(Expr::Time),
            std::sync::Arc::new(Expr::Call(
                "pre".to_string(),
                vec![Expr::Ref(last_tick_name(clock))],
            )),
        )),
    )
}

/// Whether a name appears anywhere in an expression, `pre` included -
/// which is where the bookkeeping variables are read.
pub(super) fn mentions_ref(expr: &Expr, wanted: &str) -> bool {
    match expr {
        Expr::Ref(name) => name == wanted,
        Expr::Call(_, args) => args.iter().any(|arg| mentions_ref(arg, wanted)),
        Expr::Neg(inner) | Expr::Not(inner) => mentions_ref(inner, wanted),
        Expr::Bin(_, l, r)
        | Expr::Rel(_, l, r)
        | Expr::And(l, r)
        | Expr::Or(l, r)
        | Expr::Elementwise(_, l, r) => mentions_ref(l, wanted) || mentions_ref(r, wanted),
        Expr::If(c, a, b) => {
            mentions_ref(c, wanted) || mentions_ref(a, wanted) || mentions_ref(b, wanted)
        }
        _ => false,
    }
}

/// Answer `firstTick` from the counter its partition keeps.
pub(super) fn answer_first_tick(expr: &Expr, counter: &str) -> Expr {
    let recur = |e: &Expr| answer_first_tick(e, counter);
    match expr {
        Expr::Call(name, _) if name == "firstTick" => Expr::Rel(
            crate::ast::RelOp::Eq,
            std::sync::Arc::new(Expr::Ref(counter.to_string())),
            std::sync::Arc::new(Expr::Number(1.0)),
        ),
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Elementwise(op, l, r) => Expr::Elementwise(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Rel(op, l, r) => Expr::Rel(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::And(l, r) => Expr::And(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::Or(l, r) => Expr::Or(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::If(c, a, b) => Expr::If(
            std::sync::Arc::new(recur(c)),
            std::sync::Arc::new(recur(a)),
            std::sync::Arc::new(recur(b)),
        ),
        _ => expr.clone(),
    }
}

/// What a clocked expression says once the tick has arrived.
///
/// Every conversion falls away here. A clocked variable is a discrete
/// one that keeps its value between ticks, so reading it at any tick -
/// its own, a faster one, a slower one, a shifted one - is reading the
/// variable. What the conversions did was decide which clock the
/// equation is on, and that is already settled by the time this runs.
pub(super) fn at_the_tick(
    expr: &Expr,
    clocks: &Clocks,
    clock_of: &HashMap<String, usize>,
    here: Option<usize>,
) -> Expr {
    let recur = |e: &Expr| at_the_tick(e, clocks, clock_of, here);
    match expr {
        // Sampling is reading, at the instant of the tick. The clock
        // may be named - `sample(u, c)` - or left for inference, which
        // is what a sampler block writes: `sample(u)` takes the clock
        // of whatever the equation lands on, and by the time this runs
        // that is already settled.
        Expr::Call(name, args)
            if name == "sample"
                && (args.len() == 1 || (args.len() == 2 && is_clock_expr(&args[1], clocks))) =>
        {
            recur(&args[0])
        }
        // The value from the tick before is the value from before this
        // event, which is what `pre` has always meant here.
        Expr::Call(name, args) if name == "previous" && args.len() == 1 => {
            Expr::Call("pre".to_string(), vec![recur(&args[0])])
        }
        Expr::Call(name, args) if name == "interval" && args.len() <= 1 => {
            let named = args
                .first()
                .and_then(|arg| clock_of_expr(arg, clocks, clock_of));
            match named.or(here) {
                Some(clock) => match clocks.spec(clock).interval() {
                    Some(seconds) => Expr::Number(seconds),
                    // An event clock's interval is however long the run
                    // took to raise the condition again, so it is
                    // measured rather than known: the time now, less
                    // the time at the tick before. There is no tick
                    // before the first, which is what the start
                    // interval of the constructor answers for.
                    None => elapsed_since_last_tick(clocks.spec(clock), clock),
                },
                None => Expr::Call(name.clone(), args.iter().map(recur).collect()),
            }
        }
        // `hold` asks for the value a clocked variable keeps between
        // ticks, and every sub-clock conversion asks for the value the
        // other clock last left there. Both are the variable.
        Expr::Call(name, args)
            if !args.is_empty()
                && (name == "hold"
                    || name == "noClock"
                    || SUB_CLOCK.iter().any(|(known, _)| known == name)) =>
        {
            recur(&args[0])
        }
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Elementwise(op, l, r) => Expr::Elementwise(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Rel(op, l, r) => Expr::Rel(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::And(l, r) => Expr::And(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::Or(l, r) => Expr::Or(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::If(c, a, b) => Expr::If(
            std::sync::Arc::new(recur(c)),
            std::sync::Arc::new(recur(a)),
            std::sync::Arc::new(recur(b)),
        ),
        // And the same, further down. The walk used to stop at every
        // node it did not name, and an array or an element of a call's
        // answer was one: `(r64, state64) = random(previous(state64))`
        // arrives as `random({previous(state64[1]), ...})[2]`, an
        // element of a call whose argument is an array, and the
        // `previous` inside was handed to the run untranslated, where
        // it is no function at all. `UniformNoiseXorshift64star` was
        // refused for `unknown function previous` on exactly that.
        _ if std::env::var_os("OXIDELICA_NO_TICK_WALK").is_none() => {
            expr.map_children(&mut |e| recur(e))
        }
        _ => expr.clone(),
    }
}

/// The clock an argument of `interval` stands for: a clock by name, or
/// a clocked variable, whose clock is the one being asked about.
pub(super) fn clock_of_expr(
    expr: &Expr,
    clocks: &Clocks,
    clock_of: &HashMap<String, usize>,
) -> Option<usize> {
    match expr {
        Expr::Ref(name) => clocks.by_name(name).or_else(|| clock_of.get(name).copied()),
        _ => None,
    }
}

/// Whether an argument is a clock rather than a value: a declared one,
/// a constructor, or a sub-clock conversion of either.
pub(super) fn is_clock_expr(expr: &Expr, clocks: &Clocks) -> bool {
    match expr {
        Expr::Ref(name) => clocks.by_name(name).is_some(),
        Expr::Call(name, args) => {
            name == "Clock"
                || (SUB_CLOCK.iter().any(|(known, _)| known == name)
                    && args
                        .first()
                        .is_some_and(|inner| is_clock_expr(inner, clocks)))
        }
        _ => false,
    }
}

/// A clocked variable read by a continuous equation without asking for
/// the value it holds - which is the one thing that is not allowed.
pub(super) fn clocked_outside_hold(
    expr: &Expr,
    clock_of: &HashMap<String, usize>,
) -> Option<String> {
    let recur = |e: &Expr| clocked_outside_hold(e, clock_of);
    match expr {
        // Inside `hold` is exactly where a clocked variable may be.
        Expr::Call(name, _) if name == "hold" => None,
        Expr::Ref(name) => clock_of.contains_key(name).then(|| name.clone()),
        Expr::Call(_, args) => args.iter().find_map(recur),
        Expr::Neg(inner) | Expr::Not(inner) => recur(inner),
        Expr::Bin(_, l, r)
        | Expr::Rel(_, l, r)
        | Expr::And(l, r)
        | Expr::Or(l, r)
        | Expr::Elementwise(_, l, r) => recur(l).or_else(|| recur(r)),
        Expr::If(c, a, b) => recur(c).or_else(|| recur(a)).or_else(|| recur(b)),
        _ => None,
    }
}

/// Whether a call by this name appears anywhere in an expression.
pub(super) fn mentions_call(expr: &Expr, wanted: &str) -> bool {
    let mut found = false;
    walk_calls(expr, &mut |name| {
        if name == wanted {
            found = true;
        }
    });
    found
}

/// The names an expression reads on this side of a clock boundary.
///
/// `sample`, `hold` and `noClock` are where one partition meets
/// another: what is under them belongs to the other side and says
/// nothing about this one. Everything else is read through.
pub(super) fn named_within_the_partition(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Call(name, _) if matches!(name.as_str(), "sample" | "hold" | "noClock") => {}
        Expr::Ref(name) => out.push(name.clone()),
        other => {
            // One level down, then the same rule again: the boundary
            // has to be seen at the node that holds it.
            other.map_children(&mut |child| {
                named_within_the_partition(child, out);
                child.clone()
            });
        }
    }
}

/// Visit the name of every call in an expression.
pub(super) fn walk_calls(expr: &Expr, seen: &mut impl FnMut(&str)) {
    match expr {
        Expr::Call(name, args) => {
            seen(name);
            for arg in args {
                walk_calls(arg, seen);
            }
        }
        Expr::Neg(inner) | Expr::Not(inner) => walk_calls(inner, seen),
        Expr::Bin(_, l, r)
        | Expr::Rel(_, l, r)
        | Expr::And(l, r)
        | Expr::Or(l, r)
        | Expr::Elementwise(_, l, r) => {
            walk_calls(l, seen);
            walk_calls(r, seen);
        }
        Expr::If(c, a, b) => {
            walk_calls(c, seen);
            walk_calls(a, seen);
            walk_calls(b, seen);
        }
        // A call the run walks carries its own rule for
        // differentiating it, and that rule is calls too.
        Expr::WithDerivative(value, rule, seeds) => {
            walk_calls(value, seen);
            walk_calls(rule, seen);
            for (_, seed) in seeds {
                walk_calls(seed, seen);
            }
        }
        _ => {}
    }
}

/// Put the assignments of one tick in an order where each is ready
/// when its turn comes.
pub(super) fn in_dependency_order(actions: Vec<(String, Expr)>) -> Result<Vec<WhenAction>, String> {
    let targets: Vec<String> = actions.iter().map(|(target, _)| target.clone()).collect();
    let mut placed = vec![false; actions.len()];
    let mut order = Vec::new();
    for _ in 0..actions.len() {
        let next = (0..actions.len()).find(|&index| {
            if placed[index] {
                return false;
            }
            // What the value reads, other than through `previous`.
            let mut named = Vec::new();
            collect_immediate_refs(&actions[index].1, &mut named);
            !named.iter().any(|name| {
                targets
                    .iter()
                    .enumerate()
                    .any(|(other, target)| other != index && !placed[other] && target == name)
            })
        });
        match next {
            Some(index) => {
                placed[index] = true;
                order.push(index);
            }
            None => {
                let stuck: Vec<&str> = (0..actions.len())
                    .filter(|index| !placed[*index])
                    .map(|index| targets[index].as_str())
                    .collect();
                return Err(format!(
                    "the equations on one clock depend on each other in a circle: {stuck:?}"
                ));
            }
        }
    }
    let mut actions: Vec<Option<(String, Expr)>> = actions.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .map(|index| {
            let (target, value) = actions[index].take().expect("each placed once");
            WhenAction::Assign(target, value)
        })
        .collect())
}

/// The names an expression reads at this tick: what sits inside
/// `previous` came from the tick before and does not count.
pub(super) fn collect_immediate_refs<'a>(expr: &'a Expr, out: &mut Vec<&'a str>) {
    match expr {
        Expr::Call(name, _) if name == "pre" || name == "previous" => {}
        Expr::Ref(name) => out.push(name),
        Expr::Call(_, args) => args.iter().for_each(|arg| collect_immediate_refs(arg, out)),
        Expr::Neg(inner) | Expr::Not(inner) => collect_immediate_refs(inner, out),
        Expr::Bin(_, l, r)
        | Expr::Rel(_, l, r)
        | Expr::And(l, r)
        | Expr::Or(l, r)
        | Expr::Elementwise(_, l, r) => {
            collect_immediate_refs(l, out);
            collect_immediate_refs(r, out);
        }
        Expr::If(c, a, b) => {
            collect_immediate_refs(c, out);
            collect_immediate_refs(a, out);
            collect_immediate_refs(b, out);
        }
        _ => {}
    }
}

/// Whether an event clock may be shifted by whole intervals.
/// `OXIDELICA_NO_EVENT_SHIFT` keeps the old refusal, so that one binary
/// gives both numbers.
fn event_shift_open() -> bool {
    std::env::var_os("OXIDELICA_NO_EVENT_SHIFT").is_none()
}

/// Whether clocks said as fractions of a second stand on one base clock.
/// `OXIDELICA_NO_EXACT_CLOCKS_ONE_BASE` gives each constructor a base of
/// its own again.
fn exact_clocks_share_a_base() -> bool {
    std::env::var_os("OXIDELICA_NO_EXACT_CLOCKS_ONE_BASE").is_none()
}
