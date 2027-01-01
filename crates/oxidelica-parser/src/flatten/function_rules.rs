//! What chapter 12 asks of a function and of whoever calls it, read off
//! the classes as they are written.
//!
//! Each of these ran and answered with a number. A class is judged where
//! it is built, and with it every function it calls and every function
//! those call, once over a registry.

use super::restrictions::{every_value, statements_of, with_bases};
use super::*;
use std::cell::RefCell;
use std::collections::HashSet;

/// Whether a rule is switched off, by the name of its switch.
fn open(switch: &str) -> bool {
    std::env::var_os(switch).is_some()
}

/// A public variable of a function that is neither put in nor got out:
/// `OXIDELICA_FUNCTIONS_UNHELD=1` lets it by.
fn functions_unheld() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| open("OXIDELICA_FUNCTIONS_UNHELD"))
}

/// A call of an `impure` function from where there may be none:
/// `OXIDELICA_IMPURE_UNHELD=1` lets it by.
fn impure_unheld() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| open("OXIDELICA_IMPURE_UNHELD"))
}

/// A function that reads `time`, which models and blocks have:
/// `OXIDELICA_FUNCTIONS_READ_TIME=1` lets it by.
fn time_unheld() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| open("OXIDELICA_FUNCTIONS_READ_TIME"))
}

/// A `Real` put into an `Integer` by a statement or handed to one by a
/// call: `OXIDELICA_WHOLE_FROM_REAL_STATEMENTS=1` lets it by.
fn statements_unheld() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| open("OXIDELICA_WHOLE_FROM_REAL_STATEMENTS"))
}

/// An array handed to an input whose length another argument settles:
/// `OXIDELICA_LENGTHS_UNHELD=1` lets it by.
fn lengths_unheld() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| open("OXIDELICA_LENGTHS_UNHELD"))
}

thread_local! {
    /// The functions found lawful, while the registry stands.
    static LAWFUL: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

pub(super) fn forget() {
    LAWFUL.with(|held| held.borrow_mut().clear());
}

/// Refuse a class that breaks one of these rules, or calls a function that
/// does.
pub(super) fn every_call_is_lawful(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    Reader {
        registry,
        class,
        imports,
    }
    .judge()
}

struct Reader<'a, 'b> {
    registry: &'b HashMap<&'a str, &'a ClassDef>,
    class: &'b ClassDef,
    imports: &'b [(String, String)],
}

impl<'a> Reader<'a, '_> {
    fn function(&self, name: &str) -> Option<&'a ClassDef> {
        lookup(self.registry, name, &self.class.name, self.imports)
            .filter(|found| found.kind == ClassKind::Function)
    }

    fn judge(&self) -> Result<(), String> {
        let mut called: Vec<&'a ClassDef> = Vec::new();
        let mut why = None;
        every_value(self.class, &mut |value| {
            value.for_each(&mut |inside| {
                let Expr::Call(name, given) = inside else {
                    return;
                };
                let Some(function) = self.function(name) else {
                    return;
                };
                if why.is_none() {
                    why = self.misfit(function, given);
                }
                called.push(function);
            });
        });
        if let Some(why) = why
            .or_else(|| self.real_into_whole())
            .or_else(|| self.impure_out_of_place())
        {
            return Err(why);
        }
        for function in called {
            if !LAWFUL.with(|held| held.borrow_mut().insert(function.name.clone())) {
                continue;
            }
            let reader = Reader {
                registry: self.registry,
                class: function,
                imports: &function.imports,
            };
            let judged = reader
                .loose()
                .or_else(|| reader.reads_time())
                .map_or(Ok(()), Err)
                .and_then(|()| reader.judge());
            if judged.is_err() {
                // Refused again for the next class that calls it.
                LAWFUL.with(|held| held.borrow_mut().remove(&function.name));
            }
            judged?;
        }
        Ok(())
    }

    /// Section 3.6.7: `time` is an input of every model and block, and a
    /// function is given it as an argument or not at all.
    fn reads_time(&self) -> Option<String> {
        let mut read = false;
        every_value(self.class, &mut |value| {
            value.for_each(&mut |inside| read |= matches!(inside, Expr::Time));
        });
        (read && !time_unheld()).then(|| {
            format!(
                "the function `{}` reads `time`, which only a model or a block has",
                self.class.name
            )
        })
    }

    /// Section 12.2: in the public part of a function stand its inputs and
    /// its outputs and nothing else.
    fn loose(&self) -> Option<String> {
        if functions_unheld() {
            return None;
        }
        let loose = self
            .class
            .components
            .iter()
            .find(|c| c.causality == Causality::None && !c.protected)?;
        Some(format!(
            "`{}` of the function `{}` is neither an input nor an output, and is not `protected`",
            loose.name, self.class.name
        ))
    }

    /// Section 12.3: an `impure` function is called from another, from a
    /// `when`, from the start of a model, or under `pure()`. Models are
    /// held to it and functions are not: a pure function calling an impure
    /// one is unlawful too, and the standard library does it itself, in
    /// `Random.Utilities.initializeImpureRandom` and in the reports of
    /// `Math.Matrices.Examples`. An equation that only calls, for what the
    /// call does outside, is let by for the same reason:
    /// `SolveOneNonlinearEquation.Inverse_sine` prints its answer so.
    fn impure_out_of_place(&self) -> Option<String> {
        if impure_unheld() || self.class.kind == ClassKind::Function {
            return None;
        }
        let mut found = None;
        let mut look = |value: &Expr| {
            if found.is_none() {
                found = self.impure_in(value);
            }
        };
        let class = self.class;
        let mut steady = ClassDef {
            equations: class.equations.clone(),
            asserts: class.asserts.clone(),
            for_equations: class.for_equations.clone(),
            if_equations: class.if_equations.clone(),
            ..ClassDef::empty()
        };
        for branch in steady
            .if_equations
            .iter_mut()
            .flat_map(|it| &mut it.branches)
        {
            branch.whens.clear();
        }
        every_value(&steady, &mut look);
        statements_of(&class.algorithm, false, &mut |statement| match statement {
            Statement::Assign(_, _, value)
            | Statement::TupleAssign(_, value)
            | Statement::While(value, _)
            | Statement::Assert(value, _) => look(value),
            Statement::Call(name, given) => look(&Expr::Call(name.clone(), given.clone())),
            _ => {}
        });
        for component in &class.components {
            if component.variability == Variability::Continuous {
                component.binding.iter().for_each(&mut look);
            }
        }
        found.map(|name: String| {
            format!(
                "`{}` calls the impure function `{name}`; outside a `when` and the start only \
                 another `impure` function may, or `pure({name}(...))`",
                class.name
            )
        })
    }

    fn impure_in(&self, value: &Expr) -> Option<String> {
        if let Expr::Call(name, given) = value {
            // `pure` speaks for the call it holds and not for what that
            // call is given.
            if let ("pure", [Expr::Call(_, inside)]) = (name.as_str(), given.as_slice()) {
                return inside.iter().find_map(|one| self.impure_in(one));
            }
            if let Some(function) = self.function(name).filter(|found| found.impure) {
                return Some(function.name.clone());
            }
        }
        let mut found = None;
        let _ = value.map_children(&mut |child| {
            found = found.take().or_else(|| self.impure_in(child));
            child.clone()
        });
        found
    }

    /// The type a variable of this class is declared with, where it is a
    /// predefined one written out.
    fn type_of(&self, name: &str) -> Option<String> {
        let mut found = None;
        with_bases(self.registry, self.class, 0, &mut |step| {
            let held = step.components.iter().find(|c| c.name == name);
            found = found.take().or_else(|| held.map(|c| c.type_name.clone()));
        });
        found
    }

    /// Whether a value is a `Real` whatever its names are worth.
    fn surely_real(&self, value: &Expr) -> bool {
        match value {
            Expr::Number(value) => value.fract() != 0.0,
            Expr::Time => true,
            Expr::Ref(name) => self.type_of(name).as_deref() == Some("Real"),
            Expr::Index(held, _) => self.surely_real(held),
            Expr::Neg(held) => self.surely_real(held),
            // A division is a Real whatever is divided (10.6.5).
            Expr::Bin(BinOp::Div, ..) => true,
            Expr::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul, one, other) => {
                self.surely_real(one) || self.surely_real(other)
            }
            Expr::If(_, one, other) => self.surely_real(one) || self.surely_real(other),
            Expr::NamedArg(_, value) => self.surely_real(value),
            _ => false,
        }
    }

    /// Section 6.7: nothing turns a `Real` into an `Integer` by itself.
    fn real_into_whole(&self) -> Option<String> {
        if statements_unheld() {
            return None;
        }
        let mut found = None;
        for statements in [&self.class.algorithm, &self.class.initial_algorithm] {
            statements_of(statements, true, &mut |statement| {
                let Statement::Assign(name, _, value) = statement else {
                    return;
                };
                if found.is_none()
                    && !name.contains('.')
                    && self.type_of(name).as_deref() == Some("Integer")
                    && self.surely_real(value)
                {
                    found = Some(format!(
                        "`{name}` of `{}` is an Integer and is assigned `{}`, which is Real; \
                         use `integer()`",
                        self.class.name,
                        value.describe()
                    ));
                }
            });
        }
        found
    }

    /// What a call gives that its function cannot take.
    fn misfit(&self, function: &ClassDef, given: &[Expr]) -> Option<String> {
        if !function.extends.is_empty() {
            return None;
        }
        let inputs: Vec<&Component> = function
            .components
            .iter()
            .filter(|c| c.causality == Causality::Input)
            .collect();
        let given_to = |input: &Component| {
            let at = inputs.iter().position(|one| one.name == input.name)?;
            given
                .iter()
                .enumerate()
                .find_map(|(nth, value)| match value {
                    Expr::NamedArg(name, value) => (*name == input.name).then_some(&**value),
                    value => (nth == at).then_some(value),
                })
        };
        let length = |value: &Expr| match value {
            Expr::Array(values) if !values.iter().any(|one| matches!(one, Expr::Array(_))) => {
                Some(values.len())
            }
            _ => None,
        };
        inputs.iter().find_map(|input| {
            let value = given_to(input)?;
            let place = format!("the input `{}` of `{}`", input.name, function.name);
            if !statements_unheld() && input.type_name == "Integer" && self.surely_real(value) {
                return Some(format!(
                    "{place} is an Integer and is given `{}`, which is Real; use `integer()`",
                    value.describe()
                ));
            }
            let [Expr::Call(size, of)] = input.dimensions.as_slice() else {
                return None;
            };
            let [Expr::Ref(other), Expr::Number(first)] = of.as_slice() else {
                return None;
            };
            if lengths_unheld() || size != "size" || *first != 1.0 {
                return None;
            }
            let settles = inputs.iter().find(|one| one.name == *other)?;
            let (wanted, got) = (length(given_to(settles)?)?, length(value)?);
            (wanted != got).then(|| {
                format!("{place} has the {wanted} elements of `{other}` and is given {got}")
            })
        })
    }
}
