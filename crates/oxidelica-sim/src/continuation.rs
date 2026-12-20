//! What a run carries when the model has to be built again
//! mid-flight, and the memory a `delay` reads from.

use crate::*;

/// What a remembered trace was at a moment, straight between the two
/// points either side of it.
/// Lay the profile a model starts from into entry coordinates.
///
/// It is written along ξ, and a value at ξ = p is one that entered
/// when the coordinate stood at `x - p`. Taken from the far end back
/// that is a rising sequence, which is what reading it wants.
fn seed(transport: &CompiledTransport, profile: &mut Vec<(f64, f64)>, x: f64) {
    if profile.is_empty() {
        profile.extend(
            transport
                .initial
                .iter()
                .map(|&(point, value)| (x - point, value)),
        );
    }
}

pub(crate) fn look_back(trace: &[(f64, f64)], at: f64) -> f64 {
    let Some((first_time, first_value)) = trace.first().copied() else {
        return 0.0;
    };
    if at <= first_time {
        return first_value;
    }
    let mut previous = (first_time, first_value);
    for &(time, value) in trace.iter().skip(1) {
        if time >= at {
            let span = time - previous.0;
            if span <= 0.0 {
                return value;
            }
            let across = (at - previous.0) / span;
            return previous.1 + across * (value - previous.1);
        }
        previous = (time, value);
    }
    previous.1
}

/// Glue a continuation onto the rows already produced.
///
/// The column order differs between segments - the states of each
/// selection come first in its own rows - so a continuation's rows are
/// reordered into the first segment's layout by name before they are
/// appended.
///
/// The column set is usually the same, and was once assumed always to
/// be: a rebuild can mint a different set of dummy derivatives, and
/// `TransformerTestbench` under a changed weight went from 801 columns
/// to 799 with six `der(...)` leaving and four arriving. That used to
/// be a panic. It is now a refusal naming the model and the columns
/// that differ, and not a table padded with NaN or zero: every reader
/// of the merged rows - the CSV, the final point, the plots - would
/// hand such a value to the user as a number the run produced.
pub(crate) fn append_segment(
    model: &str,
    mut merged: SimResult,
    segment: SimResult,
) -> Result<SimResult, SimError> {
    let mapping: Vec<Option<usize>> = merged
        .columns
        .iter()
        .map(|name| segment.columns.iter().position(|other| other == name))
        .collect();
    let left: Vec<&str> = merged
        .columns
        .iter()
        .zip(&mapping)
        .filter(|(_, found)| found.is_none())
        .map(|(name, _)| name.as_str())
        .collect();
    let arrived: Vec<&str> = segment
        .columns
        .iter()
        .filter(|name| !merged.columns.contains(name))
        .map(String::as_str)
        .collect();
    if !left.is_empty() || !arrived.is_empty() {
        let at = segment.rows.first().map_or(f64::NAN, |row| row[0]);
        return err(format!(
            "{model}: the states re-selected at t = {at} name different variables than the \
             run so far - {} left ({}) and {} arrived ({}) - so the two stretches of the \
             run do not make one table",
            left.len(),
            left.join(", "),
            arrived.len(),
            arrived.join(", ")
        ));
    }
    for row in &segment.rows {
        merged
            .rows
            .push(mapping.iter().flatten().map(|&from| row[from]).collect());
    }
    merged.terminated = segment.terminated;
    merged.method = segment.method;
    merged.events += segment.events;
    Ok(merged)
}

/// Whether the selection monitor holds a ratio against its own first
/// reading rather than against a fixed level. On by default;
/// `OXIDELICA_PARTIAL_SENSITIVITY=1` keeps the old weighing whole, this
/// with it.
fn relative_selection_monitor() -> bool {
    !crate::compile::partial_sensitivity()
}

impl CompiledModel {
    /// Whether the state selection is still the right one at this point.
    ///
    /// A constraint must determine its demoted victim, so the victim's
    /// sensitivity has to stay comparable to the best alternative. Once
    /// it falls below a fraction of one, the pivot that made the choice
    /// would choose differently now - and it is asked to, while the
    /// algebraic layer is still far from singular. The margin is why
    /// the switch happens in clean territory rather than at the wall.
    pub(crate) fn selection_sound(&self, values: &[f64], time: f64) -> bool {
        // A weight worked through the definitions moves slots and puts
        // them back, so it is read on a copy of the point: the point
        // itself belongs to the run.
        let mut scratch = values.to_vec();
        let mut baselines = self.selection_baselines.borrow_mut();
        if baselines.len() != self.selection_monitor.len() {
            *baselines = vec![f64::NAN; self.selection_monitor.len()];
        }
        let cone_unknown = cone_not_settled_is_unknown();
        self.selection_monitor.iter().zip(baselines.iter_mut()).all(
            |((own_weigh, alternatives), baseline)| {
                let own = own_weigh.run(&mut scratch, time).abs();
                // A weight that could not be read is not a zero and not a
                // winner: `f64::max` passes over it.
                let best = alternatives
                    .iter()
                    .map(|code| code.run(&mut scratch, time).abs())
                    .fold(0.0f64, f64::max);
                let through = matches!(own_weigh, Weigh::Through(_));
                selection_holds(own, through, best, baseline, cone_unknown)
            },
        )
    }
}

/// Whether a cone of definitions that will not settle is read by the
/// monitor as a weight not known rather than as a failed selection.
/// On by default since m410; `OXIDELICA_CONE_UNKNOWN=0` takes it back,
/// so that one binary gives both halves of a measurement.
///
/// Off, an own weight worked through the definitions that comes back
/// `NaN` compares false and the model is selected again. That is right
/// where the weight was a number before and has stopped being one, and
/// wrong where the cone has to invert something that is not invertible
/// everywhere: `SMEE_Generator` under `OXIDELICA_SUPPLY_ONCE=5` weighs
/// `psi_ms[1]` through `RotationMatrix[1,1] = cos(gamma)` solved for
/// `gamma`, which has no answer once the moved cosine leaves [-1, 1],
/// and the re-selection that followed could not find the same states
/// again (docs/ANALYSIS.md, m407). On, such a weight is passed over the
/// way an alternative of zero already is. Taken with the chain of
/// `OXIDELICA_SUPPLY_ONCE=5`, whose pair it was measured in.
fn cone_not_settled_is_unknown() -> bool {
    cone_unknown_said(std::env::var("OXIDELICA_CONE_UNKNOWN").ok().as_deref())
}

/// What the switch says: only a `0` turns the reading off.
pub(crate) fn cone_unknown_said(said: Option<&str>) -> bool {
    said != Some("0")
}

/// One record of the selection monitor: whether its victim's weight
/// `own` still holds against the best alternative `best`. `through`
/// says the own weight was worked through a cone of definitions, and
/// `cone_unknown` whether such a weight that would not settle is read
/// as not known (see [`cone_not_settled_is_unknown`]).
pub(crate) fn selection_holds(
    own: f64,
    through: bool,
    best: f64,
    baseline: &mut f64,
    cone_unknown: bool,
) -> bool {
    if cone_unknown && through && own.is_nan() {
        return true;
    }
    // A selection goes bad by its ratio falling, not by the ratio
    // standing below a level. The first build weighs by the
    // residual's own slope and the monitor through the
    // definitions, and the two can disagree from the first step
    // by a constant: a gear of one to ten weighs its two sides
    // at 0.1 and 1.0 for the whole run, and the level of 0.15
    // read that ratio as a crossing and rebuilt the model into
    // one whose algebra was NaN. So the ratio of the first check
    // of this stretch is its own reference, capped at one so a
    // choice the monitor agrees with is held to the level as
    // before; a reference of zero or one not known says the
    // choice was not sound to begin with, and gets the level.
    let mut level = 1.0;
    if relative_selection_monitor() {
        // With no alternative that weighs anything, the pivot
        // asked again has nothing to prefer, and a rebuild can
        // only take the same victim or one by order. At the
        // start of `GearConstraint` a cylinder's position
        // against the gear's angle read an own weight that was
        // not known - a definition in its reach does not move
        // with its own name there - beside an alternative of
        // exactly zero, and the rebuild that followed was one
        // nobody could have wanted.
        if best == 0.0 {
            return true;
        }
        if baseline.is_nan() && best > 0.0 && own.is_finite() {
            *baseline = own / best;
        }
        if baseline.is_finite() && *baseline > 0.0 {
            level = baseline.min(1.0);
        }
    }
    // An own weight that could not be read compares false, and
    // the selection is made again, exactly as before.
    own >= 0.15 * level * best
}

impl CompiledModel {
    /// Put each delayed value in its slot, read from what the run has
    /// remembered. Before the delay has elapsed the answer is the
    /// value the run started from, as the specification asks.
    pub(crate) fn fill_delays(&self, t: f64, values: &mut [f64]) {
        if self.delays.is_empty() {
            return;
        }
        let history = self.history.borrow();
        for (delay, trace) in self.delays.iter().zip(history.iter()) {
            // Before anything has been remembered, a delay is worth
            // what its expression is worth now: `delay(u, T)` is `u`
            // at the start time, which is what the language says. The
            // empty trace used to answer zero instead, and zero is not
            // a value every expression can be read at -
            // `Electrical.Digital`'s transport delay indexes a table
            // of logic values by it and `LogicValues[0]` has no
            // element, so the whole of the first delay came out NaN.
            values[delay.slot] = if trace.is_empty() {
                delay.source.run(values, t)
            } else {
                look_back(trace, t - delay.seconds)
            };
        }
    }

    /// Put the point the run starts from into every delay's memory.
    ///
    /// A `delay(u, T)` is `u` at the start time until `T` has passed,
    /// which is what the language says and what an empty memory cannot
    /// answer: `look_back` over nothing gives zero, and zero is not a
    /// value every expression can be read at. `Electrical.Digital`'s
    /// transport delay indexes a table of logic values by it, and
    /// `LogicValues[0]` has no element, so the whole of the first
    /// delay was written as NaN. The start point is remembered before
    /// the initial event rather than after it, because the event's own
    /// iteration reads the delay while it settles.
    ///
    /// What is remembered has to be a point rather than the template,
    /// since the expression being delayed is usually an algebraic one:
    /// `xr = Integer(pre(x))` is worth nothing until the stages have
    /// run. A point that cannot be evaluated at all is left alone -
    /// the run meets that refusal for itself a moment later, with its
    /// own message.
    pub(crate) fn seed_delays(
        &self,
        t: f64,
        y: &[f64],
        values: &mut [f64],
        scratch: &mut Vec<f64>,
        alg_guess: &mut [f64],
    ) {
        if self.delays.is_empty() {
            return;
        }
        if self.eval_point(t, y, values, scratch, alg_guess).is_err() {
            return;
        }
        self.remember_delays(t, values);
        self.fill_delays(t, values);
    }

    /// Read each profile a unit ahead and a unit behind, so the two
    /// boundary equations have both readings to choose between.
    ///
    /// This runs after the states are placed, since the coordinate the
    /// profile is read at is one of them.
    pub(crate) fn fill_transports(&self, t: f64, values: &mut [f64]) {
        if self.transports.is_empty() {
            return;
        }
        let mut profiles = self.profiles.borrow_mut();
        for (transport, profile) in self.transports.iter().zip(profiles.iter_mut()) {
            let x = transport.x.run(values, t);
            // The first point reads the profile before anything has
            // been put into it, and what it should read is the one the
            // model started from.
            seed(transport, profile, x);
            values[transport.at_zero_slot] = look_back(profile, x);
            values[transport.at_one_slot] = look_back(profile, x - 1.0);
        }
    }

    /// Put what is entering into each profile, at the coordinate it
    /// entered at.
    ///
    /// A reversal makes part of the profile wrong rather than merely
    /// old: what was pushed ahead of the current coordinate never
    /// happened as far as the new direction is concerned, so it goes.
    pub(crate) fn remember_transports(&self, t: f64, values: &[f64]) {
        if self.transports.is_empty() {
            return;
        }
        let mut profiles = self.profiles.borrow_mut();
        for (transport, profile) in self.transports.iter().zip(profiles.iter_mut()) {
            let x = transport.x.run(values, t);
            let forward = transport.positive.run(values, t) != 0.0;
            seed(transport, profile, x);
            let entering = if forward {
                transport.in0.run(values, t)
            } else {
                transport.in1.run(values, t)
            };
            // The flow writes the end it enters by, and everything
            // beyond that end has left the pipe - or, after a
            // reversal, never was in it.
            if forward {
                profile.retain(|&(key, _)| key < x);
                profile.push((x, entering));
            } else {
                profile.retain(|&(key, _)| key > x - 1.0);
                profile.insert(0, (x - 1.0, entering));
            }
        }
    }

    /// Remember what each delayed expression is at a point the run has
    /// settled on. Only accepted points are remembered: a rejected
    /// step or a Newton iteration would put the past out of order.
    pub(crate) fn remember_delays(&self, t: f64, values: &[f64]) {
        self.remember_transports(t, values);
        if self.delays.is_empty() {
            return;
        }
        let mut history = self.history.borrow_mut();
        for (delay, trace) in self.delays.iter().zip(history.iter_mut()) {
            let value = delay.source.run(values, t);
            match trace.last() {
                Some((last, _)) if t <= *last + 1e-15 => {}
                _ => trace.push((t, value)),
            }
        }
    }

    /// The longest step that keeps every delay looking at a past the
    /// run has already been through.
    pub(crate) fn delay_step_limit(&self) -> f64 {
        self.delays
            .iter()
            .map(|delay| delay.seconds)
            .fold(f64::INFINITY, f64::min)
    }

    /// Whether the branch each run-time `if` equation was compiled for
    /// is still the branch that holds.
    ///
    /// The event machinery puts the step a hair past the crossing, so
    /// at the point this is asked the relation has already switched and
    /// the answer is unambiguous.
    pub(crate) fn mode_holds(&self, values: &[f64], time: f64) -> bool {
        self.mode_monitor.iter().all(|(conditions, compiled_for)| {
            let now = conditions
                .iter()
                .position(|condition| condition.run(values, time) != 0.0)
                .unwrap_or(conditions.len());
            now == *compiled_for
        })
    }

    /// The stall a segment reports: the point it resumes from is the
    /// last row it *recorded*, never a re-evaluation at the breakdown -
    /// the algebraic layer is exactly what cannot be trusted there.
    pub(crate) fn stall_at_last_row(
        &self,
        columns: Vec<String>,
        rows: Vec<Vec<f64>>,
        method: SolverMethod,
        mode_change: bool,
    ) -> Result<AdaptiveOutcome, SimError> {
        let Some(last) = rows.last() else {
            return err("the run stalled before producing a single point".to_string());
        };
        let mut values: crate::compile::FxMap<String, f64> =
            self.parameters.iter().cloned().collect();
        for (name, value) in columns.iter().zip(last).skip(1) {
            values.insert(name.clone(), *value);
        }
        let time = last[0];
        Ok(AdaptiveOutcome::Stalled(Stall {
            partial: SimResult {
                columns,
                rows,
                parameters: self.parameters.clone(),
                terminated: None,
                method,
                reselections: 0,
                events: self.events_changed.get(),
            },
            time,
            values,
            mode_change,
        }))
    }
}
