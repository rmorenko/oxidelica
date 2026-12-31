//! Component declarations and the modifiers that reach into them.

use super::*;

/// Give a redeclaration what its constraining clause writes, where it
/// does not say otherwise itself.
pub(crate) fn fill_in(
    held: &Constrained,
    modifiers: &mut Vec<(String, Expr)>,
    each_modifiers: &mut Vec<String>,
) {
    for (key, value) in &held.modifiers {
        if !modifiers.iter().any(|(known, _)| known == key) {
            modifiers.push((key.clone(), value.clone()));
            if held.each_modifiers.contains(key) {
                each_modifiers.push(key.clone());
            }
        }
    }
}

/// Whether a package written short where a class is replaced loses what it
/// was given: `OXIDELICA_REDECLARED_PACKAGES_FORGET=1`, the old reading.
pub(crate) fn redeclared_packages_forget() -> bool {
    static FORGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORGET.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARED_PACKAGES_FORGET").is_some())
}

/// The same for what the clause redeclares.
pub(crate) fn fill_redeclares(held: &[Redeclare], inside: &mut Vec<Redeclare>) {
    for redeclare in held {
        if !inside.iter().any(|known| known.name == redeclare.name) {
            inside.push(redeclare.clone());
        }
    }
}

impl Parser {
    /// One declaration clause: prefixes, a type, and the components
    /// declared with it.
    ///
    /// The clause is what the grammar calls a `component_clause`, and
    /// it may declare several: `parameter Real a = 1, b = 2;`. The
    /// dimensions may be written on the type rather than on the name -
    /// `FixedHeatFlow[n] heat` is `FixedHeatFlow heat[n]` - and where
    /// both are written they stack, the clause's first.
    pub(super) fn declaration(&mut self) -> Result<Vec<Component>, ParseError> {
        // Declaration prefixes may come in any order the specification
        // allows: `inner replaceable parameter Real k`.
        let mut variability = Variability::Continuous;
        let mut flow = false;
        let mut stream = false;
        let mut causality = Causality::None;
        let mut scope = Scope::Local;
        let mut replaceable = false;
        let mut redeclaration = false;
        let mut is_final = false;
        loop {
            match self.peek() {
                Token::Parameter => variability = Variability::Parameter,
                Token::Constant => variability = Variability::Constant,
                Token::Discrete => variability = Variability::Discrete,
                Token::Flow => flow = true,
                Token::Stream => stream = true,
                Token::Input => causality = Causality::Input,
                Token::Output => causality = Causality::Output,
                Token::Inner => scope = Scope::Inner,
                // `inner outer x` owns the instance and refers to the
                // enclosing one; owning is what creates the variables.
                Token::Outer if scope != Scope::Inner => scope = Scope::Outer,
                Token::Outer => {}
                Token::Replaceable => replaceable = true,
                Token::Redeclare => redeclaration = true,
                Token::Final => is_final = true,
                Token::Each => {}
                _ => break,
            }
            self.bump();
        }

        let type_name = self.dotted_name("component type")?;
        // `Real T[N, 3]` — dimensions are constant expressions, except
        // for `Real v[:]`, where a colon leaves the length to whatever
        // the argument at the call site turns out to be.
        let shared_dimensions = self.array_dimensions()?;

        let mut declared = Vec::new();
        loop {
            let name = self.ident("component name")?;
            let mut dimensions = shared_dimensions.clone();
            dimensions.extend(self.array_dimensions()?);

            let mut start = None;
            let mut fixed = None;
            let mut fixed_expr = None;
            let mut unit = None;
            let (mut min, mut max) = (None, None);
            let mut nominal = None;
            let mut state_select = None;
            let mut modifiers = Vec::new();
            let mut redeclares = Vec::new();
            let mut each_modifiers = Vec::new();
            let mut final_modifiers = Vec::new();
            if self.peek() == &Token::LParen {
                if matches!(
                    type_name.as_str(),
                    "Real" | "Integer" | "Boolean" | "String"
                ) {
                    self.bump();
                    let mut written: Vec<String> = Vec::new();
                    loop {
                        let mut has_final = false;
                        while matches!(self.peek(), Token::Final | Token::Each) {
                            if self.peek() == &Token::Each
                                && dimensions.is_empty()
                                && !crate::flatten::breaks_unheld()
                            {
                                return Err(self.err(format!(
                                    "`{name}` is no array, and `each` in its modifiers has \
                                     nothing to be spread over"
                                )));
                            }
                            has_final |= self.bump() == Token::Final;
                        }
                        let attr = self.ident("attribute name")?;
                        if has_final {
                            final_modifiers.push(attr.clone());
                        }
                        if !crate::flatten::modifiers_unheld() {
                            if !crate::flatten::attribute_of(&type_name, &attr) {
                                return Err(
                                    self.err(format!("`{type_name}` has no attribute `{attr}`"))
                                );
                            }
                            if written.contains(&attr) {
                                return Err(
                                    self.err(format!("`{attr}` is modified twice in one list"))
                                );
                            }
                            written.push(attr.clone());
                        }
                        self.expect(&Token::Assign, "`=` in attribute")?;
                        match attr.as_str() {
                            "start" => start = Some(self.expr()?),
                            "min" => min = Some(self.expr()?),
                            "nominal" => nominal = Some(self.expr()?),
                            "stateSelect" => state_select = Some(self.expr()?),
                            "max" => max = Some(self.expr()?),
                            "fixed" => {
                                // `fixed` is a Boolean attribute, and
                                // the language lets an attribute be
                                // given any expression of its type:
                                // the fluid valves write
                                // `Av(fixed = CvData == CvTypes.Av)`,
                                // which says the coefficient is given
                                // where the model chose to give it and
                                // solved for where it did not.
                                //
                                // Only a literal settles the flag
                                // here, where nothing is known yet.
                                // Anything else is read and left
                                // unsettled rather than refused: a
                                // declaration the language allows is
                                // not a mistake, and treating an
                                // expression as `false` - which the
                                // attribute road below did - says the
                                // initialisation must solve for a
                                // parameter the model may well have
                                // given a value.
                                let expr = self.expr()?;
                                fixed = match &expr {
                                    Expr::Bool(yes) => Some(*yes),
                                    // A number is not a truth, and the
                                    // language does not convert one to
                                    // the other: `fixed = 1` is a type
                                    // error whichever way it is read.
                                    Expr::Number(_) | Expr::Str(_) => {
                                        return Err(self.err(
                                            "fixed expects true/false, found a number".to_string(),
                                        ))
                                    }
                                    _ => {
                                        fixed_expr = Some(expr);
                                        None
                                    }
                                };
                            }
                            "unit" => match self.bump() {
                                Token::Str(text) => unit = Some(text),
                                other => {
                                    return Err(
                                        self.err(format!("unit expects a string, found `{other}`"))
                                    )
                                }
                            },
                            // The remaining attributes (quantity,
                            // stateSelect, …) describe the variable rather
                            // than the equations: parsed and dropped.
                            _ => {
                                self.modifier_value()?;
                            }
                        }
                        match self.peek() {
                            Token::Comma => {
                                self.bump();
                            }
                            Token::RParen => {
                                self.bump();
                                break;
                            }
                            other => {
                                return Err(self.err(format!(
                                    "expected `,` or `)` in attributes, found `{other}`"
                                )))
                            }
                        }
                    }
                } else {
                    let broken;
                    (
                        modifiers,
                        redeclares,
                        each_modifiers,
                        broken,
                        final_modifiers,
                    ) = self.modifier_list()?;
                    self.leaves_nothing_out(&broken)?;
                }
            }

            let binding = if self.peek() == &Token::Assign {
                self.bump();
                Some(self.expr()?)
            } else {
                None
            };

            // `constrainedby Interface(...)` and the condition `if expr` may
            // follow the declaration, in either order.
            let mut constrained_by = None;
            let mut constraint_gives = None;
            let mut condition = None;
            loop {
                match self.peek() {
                    Token::ConstrainedBy => {
                        self.bump();
                        constrained_by = Some(self.dotted_name("constraining type")?);
                        let mut gives = (Vec::new(), Vec::new());
                        // MLS 7.3.2: the modifiers of a constraining
                        // clause are applied to the declaration and to
                        // every later redeclaration, and the
                        // declaration's own override them. Dropped,
                        // `constrainedby PartialBooleanMISO(nu = nu)`
                        // left a logical clock's combinator at its
                        // default of no inputs where the clock has two,
                        // and `min` of the empty input was the only
                        // thing that said so.
                        if self.peek() == &Token::LParen {
                            let (constraint_modifiers, held, _, _, _) = self.modifier_list()?;
                            gives = (constraint_modifiers.clone(), held.clone());
                            if !class_redeclares_lost() {
                                redeclares.extend(held);
                            }
                            if std::env::var_os("OXIDELICA_NO_CONSTRAINT_MODIFIERS").is_none() {
                                for (key, value) in constraint_modifiers {
                                    if !modifiers.iter().any(|(k, _)| *k == key) {
                                        modifiers.push((key, value));
                                    }
                                }
                            }
                        }
                        constraint_gives = Some(gives);
                    }
                    Token::If => {
                        self.bump();
                        condition = Some(self.expr()?);
                    }
                    _ => break,
                }
            }

            // 7.3.2: what cannot be replaced has nothing to constrain.
            if constrained_by.is_some() && !replaceable && !crate::flatten::constraints_unmet() {
                return Err(self.err(format!(
                    "`{name}` has a `constrainedby` and is not `replaceable`"
                )));
            }
            let description = self.opt_string();
            let mut annotated = Annotated::default();
            if self.peek() == &Token::Annotation {
                self.annotation_body(&mut annotated)?;
            }

            declared.push(Component {
                name,
                type_name: type_name.clone(),
                flow,
                stream,
                dimensions,
                causality,
                modifiers,
                variability,
                start,
                start_from_type: false,
                start_given_by_package: None,
                fixed,
                fixed_expr,
                unit,
                min,
                max,
                nominal,
                state_select,
                binding,
                description,
                scope,
                replaceable,
                constrained_by,
                constraint_gives,
                condition,
                redeclares,
                redeclaration,
                is_final,
                // Which section a declaration stood in is known where
                // the sections are read, and set there.
                protected: false,
                each_modifiers,
                annotations: annotated.kept,
                // Nothing is expanded yet; flattening sets it on the
                // elements it makes.
                final_modifiers,
                element_of_an_array: false,
            });
            match self.bump() {
                Token::Comma => continue,
                Token::Semi => break,
                other => {
                    return Err(self.err(format!(
                        "expected `,` or `;` after a declaration, found `{other}`"
                    )))
                }
            }
        }
        Ok(declared)
    }

    /// `[N, 3]` after a type or a name, when one is written there.
    fn array_dimensions(&mut self) -> Result<Vec<Expr>, ParseError> {
        let mut dimensions = Vec::new();
        if self.peek() != &Token::LBracket {
            return Ok(dimensions);
        }
        self.bump();
        loop {
            dimensions.push(self.subscript()?);
            match self.bump() {
                Token::Comma => continue,
                Token::RBracket => break,
                other => {
                    return Err(self.err(format!(
                        "expected `,` or `]` in array dimensions, found `{other}`"
                    )))
                }
            }
        }
        Ok(dimensions)
    }

    /// `( name = expr, sub(name = expr), redeclare Type name, ... )` —
    /// component and `extends` modifiers.
    ///
    /// Nested modifiers are flattened into dotted names, so
    /// `inertia(J = 2, phi(start = 1))` yields `inertia.J` and
    /// `inertia.phi.start`; instantiation routes a dotted name to the
    /// child component or, for a primitive, to its attribute. Values
    /// that are strings (units, descriptive text) carry no meaning for
    /// the compiler and are dropped.
    pub(super) fn modifier_list(&mut self) -> Result<Modifications, ParseError> {
        self.expect(&Token::LParen, "modifier list")?;
        let mut modifiers = Vec::new();
        let mut redeclares = Vec::new();
        let mut each_names = Vec::new();
        let mut broken = Vec::new();
        let mut finals = Vec::new();
        // An empty list, `Interface()`, modifies nothing.
        if self.peek() == &Token::RParen {
            self.bump();
            return Ok((modifiers, redeclares, each_names, broken, finals));
        }
        loop {
            let mut has_each = false;
            let mut has_final = false;
            while matches!(self.peek(), Token::Final | Token::Each) {
                has_each |= self.peek() == &Token::Each;
                has_final |= self.peek() == &Token::Final;
                self.bump();
            }
            if self.peek() == &Token::Break {
                // Selective extension: `break f` leaves out a component
                // of the base, `break connect(a, b)` one connection.
                self.bump();
                if self.peek() == &Token::Connect {
                    self.bump();
                    self.expect(&Token::LParen, "`(` after break connect")?;
                    let a = self.component_ref()?;
                    self.expect(&Token::Comma, "`,` in break connect")?;
                    let b = self.component_ref()?;
                    self.expect(&Token::RParen, "`)` after break connect")?;
                    broken.push(Deselect::Connection(a, b));
                } else {
                    broken.push(Deselect::Component(self.component_ref()?));
                }
            } else if self.peek() == &Token::Redeclare {
                let (redeclare, inside, value) = self.redeclaration()?;
                // `redeclare Real a = 6` gives `a` what `a = 6` would.
                if let Some(value) = value {
                    modifiers.push((redeclare.name.clone(), value));
                }
                // And `redeclare Real a(start = 6)` what `a(start = 6)`
                // would: the attributes are read under that name.
                if !redeclare.class_level && !redeclared_attributes_lost() {
                    let dotted = |attribute: &String| format!("{}.{attribute}", redeclare.name);
                    modifiers.extend(
                        redeclare
                            .modifiers
                            .iter()
                            .filter(|(attribute, _)| ATTRIBUTES.contains(&attribute.as_str()))
                            .map(|(attribute, value)| (dotted(attribute), value.clone())),
                    );
                    each_names.extend(
                        redeclare
                            .each_modifiers
                            .iter()
                            .filter(|attribute| ATTRIBUTES.contains(&attribute.as_str()))
                            .map(dotted),
                    );
                }
                redeclares.push(redeclare);
                redeclares.extend(inside);
            } else {
                let name = self.component_ref()?;
                if has_each {
                    each_names.push(name.clone());
                }
                if has_final {
                    finals.push(name.clone());
                }
                if self.peek() == &Token::LParen {
                    let (nested, nested_redeclares, nested_each, nested_break, nested_final) =
                        self.modifier_list()?;
                    self.leaves_nothing_out(&nested_break)?;
                    modifiers.extend(
                        nested
                            .into_iter()
                            .map(|(sub, value)| (format!("{name}.{sub}"), value)),
                    );
                    finals.extend(nested_final.into_iter().map(|sub| format!("{name}.{sub}")));
                    each_names.extend(nested_each.into_iter().map(|sub| format!("{name}.{sub}")));
                    redeclares.extend(nested_redeclares.into_iter().map(|mut r| {
                        r.name = format!("{name}.{}", r.name);
                        r
                    }));
                }
                // A binding may follow a nested list: `x(unit = "m") = 3`.
                if self.peek() == &Token::Assign {
                    self.bump();
                    if let Some(value) = self.modifier_value()? {
                        modifiers.push((name, value));
                    }
                    // A description may follow the value, as it may
                    // follow a declaration: `y(unit = "W") = 3 "power"`.
                    self.opt_string();
                } else {
                    // A nested list may be followed by a description
                    // rather than a value - `extends Sensor(y(unit =
                    // "W") "enthalpy flow")` is how the standard
                    // library documents what it redeclares - and the
                    // description belongs to the modifier, not to the
                    // list after it.
                    self.opt_string();
                    if !self.at_modifier_end() {
                        return Err(self.err(format!(
                            "expected `=` or a nested modifier list after `{name}`, found `{}`",
                            self.peek()
                        )));
                    }
                }
            }
            match self.bump() {
                Token::Comma => continue,
                Token::RParen => break,
                other => {
                    return Err(
                        self.err(format!("expected `,` or `)` in modifiers, found `{other}`"))
                    )
                }
            }
        }
        // 7.4: what is left out is left out once, and is not there to be
        // modified or redeclared.
        if !crate::flatten::breaks_unheld() {
            for (nth, one) in broken.iter().enumerate() {
                let Deselect::Component(gone) = one else {
                    continue;
                };
                let of = |name: &str| {
                    name.strip_prefix(gone.as_str())
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                };
                let twice = broken[..nth]
                    .iter()
                    .any(|other| matches!(other, Deselect::Component(name) if name == gone));
                if twice
                    || modifiers.iter().any(|(name, _)| of(name))
                    || redeclares.iter().any(|r| of(&r.name))
                {
                    return Err(self.err(format!(
                        "`{gone}` is left out by a `break` and named again in the same list"
                    )));
                }
            }
        }
        // 7.2: one modifier per element in one list. Written twice,
        // `a(k = 3, k = 4)` kept the first and said nothing.
        if !crate::flatten::modifiers_unheld() {
            for (nth, (name, _)) in modifiers.iter().enumerate() {
                if modifiers[..nth].iter().any(|(other, _)| other == name) {
                    return Err(self.err(format!("`{name}` is modified twice in one list")));
                }
            }
        }
        Ok((modifiers, redeclares, each_names, broken, finals))
    }

    /// Refuse a `break` where nothing is extended: 7.4 gives it to the
    /// `extends` clause, and on a component it was read and dropped.
    fn leaves_nothing_out(&self, broken: &[Deselect]) -> Result<(), ParseError> {
        match broken.is_empty() || crate::flatten::modifiers_unheld() {
            true => Ok(()),
            false => Err(self.err("`break` is written in an `extends` clause only".to_string())),
        }
    }

    /// Whether the current token closes a modifier or the whole list.
    pub(super) fn at_modifier_end(&self) -> bool {
        matches!(self.peek(), Token::Comma | Token::RParen)
    }

    /// The value of one modifier. `None` means the value was a string:
    /// the compiler has no use for it, so the modifier is dropped.
    pub(super) fn modifier_value(&mut self) -> Result<Option<Expr>, ParseError> {
        Ok(Some(self.expr()?))
    }

    /// The `constrainedby` of a redeclaration, where it wrote one. The
    /// grammar has it only after `replaceable`, and one without is read
    /// all the same, as it always was.
    fn redeclared_constraint(&mut self) -> Result<Option<Box<Constrained>>, ParseError> {
        if self.peek() != &Token::ConstrainedBy {
            return Ok(None);
        }
        self.bump();
        let class = self.dotted_name("constraining class")?;
        let (modifiers, inside, each_modifiers) = match self.peek() == &Token::LParen {
            true => {
                let (modifiers, inside, each_modifiers, broken, _) = self.modifier_list()?;
                self.leaves_nothing_out(&broken)?;
                (modifiers, inside, each_modifiers)
            }
            false => Default::default(),
        };
        if crate::flatten::redeclared_constraints_unheard() {
            return Ok(None);
        }
        Ok(Some(Box::new(Constrained {
            class,
            modifiers,
            each_modifiers,
            inside,
        })))
    }

    /// A package written short in the place of another, `P0(k = 6)`, made
    /// a class of its own beside the class being read, since a name has
    /// nowhere to carry the `k`. Answers with the name it was given.
    pub(super) fn mint_package(
        &mut self,
        name: &str,
        at: usize,
        base: String,
        modifiers: &mut Vec<(String, Expr)>,
        final_modifiers: Vec<String>,
        redeclares: &mut Vec<Redeclare>,
    ) -> String {
        let minted = format!("{name}$redeclared{at}");
        self.minted.push(ClassDef {
            kind: ClassKind::Package,
            name: minted.clone(),
            written_short: true,
            extends: vec![Extend {
                base,
                modifiers: std::mem::take(modifiers),
                final_modifiers,
                redeclares: std::mem::take(redeclares),
                broken: Vec::new(),
                from_base: false,
                protected: false,
            }],
            ..ClassDef::empty()
        });
        minted
    }

    /// `redeclare [replaceable] Type name(modifiers) [constrainedby C]`
    /// inside a modifier list.
    ///
    /// What the modifiers of a redeclared component redeclare in their
    /// turn comes back beside it, under the component's own name:
    /// `redeclare D a(redeclare package S = Q)` is the `a.S` that
    /// `a(redeclare package S = Q)` would have written, and goes down
    /// the same road.
    pub(super) fn redeclaration(
        &mut self,
    ) -> Result<(Redeclare, Vec<Redeclare>, Option<Expr>), ParseError> {
        self.expect(&Token::Redeclare, "redeclare")?;
        let mut replaceable = false;
        while matches!(self.peek(), Token::Replaceable | Token::Final | Token::Each) {
            replaceable |= self.peek() == &Token::Replaceable;
            self.bump();
        }
        // `redeclare package Medium = Oil` swaps a class alias.
        if matches!(
            self.peek(),
            Token::Package
                | Token::Model
                | Token::Block
                | Token::Function
                | Token::Record
                | Token::Connector
        ) {
            let of_a_package = self.peek() == &Token::Package;
            let handing = std::mem::take(&mut self.handing_package);
            let at = self.pos;
            let kind = match self.bump() {
                Token::Model => Some(ClassKind::Model),
                Token::Block => Some(ClassKind::Block),
                Token::Record => Some(ClassKind::Record),
                Token::Function => Some(ClassKind::Function),
                _ => None,
            };
            let name = self.ident("redeclared class name")?;
            self.expect(&Token::Assign, "`=` in a class redeclaration")?;
            let target = self.dotted_name("replacement class")?;
            // What the redeclaration writes on its target is kept:
            // `redeclare function f = g(a = 1)` fills in some of that
            // function's inputs and leaves the rest to the call,
            // which is partial application written where a
            // declaration goes. The pumps of the standard library ask
            // for their characteristics this way.
            let mut modifiers = Vec::new();
            let mut each_modifiers = Vec::new();
            let mut inside = Vec::new();
            let mut finals = Vec::new();
            if self.peek() == &Token::LParen {
                let broken;
                (modifiers, inside, each_modifiers, broken, finals) = self.modifier_list()?;
                self.leaves_nothing_out(&broken)?;
            }
            if class_redeclares_lost() {
                inside.clear();
            }
            let constraint = self.redeclared_constraint()?;
            // What a redeclared package is given is judged elsewhere.
            if let (Some(held), false) = (&constraint, of_a_package) {
                fill_in(held, &mut modifiers, &mut each_modifiers);
                fill_redeclares(&held.inside, &mut inside);
            }
            self.handing_package = handing;
            // `package P2 = P0(redeclare model Q = E(p = 6))` names `E`,
            // and a name has nowhere to carry `p`: every `Q` of `P2` read
            // the default. So the replacement is a class of its own there.
            let mut target = target;
            if let (true, Some(kind)) = (
                handing && target != name && !(modifiers.is_empty() && inside.is_empty()),
                kind,
            ) {
                let held = ClassDef {
                    kind,
                    name: format!("{name}$redeclared{at}"),
                    replaceable,
                    extends: vec![Extend {
                        base: target,
                        modifiers: std::mem::take(&mut modifiers),
                        final_modifiers: Vec::new(),
                        redeclares: std::mem::take(&mut inside),
                        broken: Vec::new(),
                        from_base: false,
                        protected: false,
                    }],
                    ..ClassDef::empty()
                };
                target = held.name.clone();
                self.minted.push(held);
            }
            // `redeclare package Q = P0(k = 6)` is a package with a `k` of
            // its own (4.5.1), and gave the `k` of `P0`.
            if of_a_package && !redeclared_packages_forget() {
                if let Some(held) = &constraint {
                    fill_in(held, &mut modifiers, &mut each_modifiers);
                }
            }
            if of_a_package && !modifiers.is_empty() && !redeclared_packages_forget() {
                target = self.mint_package(&name, at, target, &mut modifiers, finals, &mut inside);
                each_modifiers.clear();
            }
            self.opt_string();
            let redeclare = Redeclare {
                name,
                type_name: target,
                through: None,
                modifiers,
                each_modifiers,
                class_level: true,
                inside,
                dimensions: Vec::new(),
                replaceable,
                variability: None,
                causality: None,
                constraint,
            };
            return Ok((redeclare, Vec::new(), None));
        }
        // `redeclare type T = Real(start = 6)` is a definition and not a
        // name, so it is given one in the class being read.
        // `OXIDELICA_REDECLARED_TYPES_UNHEARD=1` refuses it, as before.
        if self.peek() == &Token::Type && !crate::flatten::redeclared_types_unheard() {
            let at = self.pos;
            self.bump();
            let name = self.ident("redeclared type name")?;
            self.expect(&Token::Assign, "`=` in a type redeclaration")?;
            let mut held = ClassDef {
                kind: ClassKind::Type,
                name: format!("{name}$redeclared{at}"),
                ..ClassDef::empty()
            };
            if self.peek() == &Token::Enumeration {
                held.enumeration = self.enumeration_literals()?;
            } else {
                let base = self.dotted_name("replacement type")?;
                held.alias_dimensions = self.type_dimensions()?;
                let mut written = Vec::new();
                if self.peek() == &Token::LParen {
                    let scalar =
                        held.alias_dimensions.is_empty() && super::classes::is_predefined(&base);
                    (written, held.alias_unit, held.alias_finals) = self.type_attributes(scalar)?;
                }
                held.alias_of = Some((base, written));
            }
            let constraint = self.redeclared_constraint()?;
            self.opt_string();
            let redeclare = Redeclare {
                name,
                type_name: held.name.clone(),
                through: None,
                modifiers: Vec::new(),
                each_modifiers: Vec::new(),
                class_level: true,
                inside: Vec::new(),
                dimensions: Vec::new(),
                replaceable,
                variability: None,
                causality: None,
                constraint,
            };
            self.minted.push(held);
            return Ok((redeclare, Vec::new(), None));
        }
        // A variable may repeat its prefixes, or tighten them.
        let mut variability = None;
        let mut causality = None;
        loop {
            match self.peek() {
                Token::Parameter => variability = Some(Variability::Parameter),
                Token::Constant => variability = Some(Variability::Constant),
                Token::Discrete => variability = Some(Variability::Discrete),
                Token::Input => causality = Some(Causality::Input),
                Token::Output => causality = Some(Causality::Output),
                _ => break,
            }
            self.bump();
        }
        let type_name = self.dotted_name("redeclared type")?;
        let name = self.ident("redeclared component name")?;
        // `redeclare D a[2]` repeats the lengths of what it replaces.
        let dimensions = match self.peek() == &Token::LBracket {
            true => self.type_dimensions()?,
            false => Vec::new(),
        };
        let (mut modifiers, mut each_modifiers, inside) = if self.peek() == &Token::LParen {
            let (modifiers, inside, each_modifiers, broken, _) = self.modifier_list()?;
            self.leaves_nothing_out(&broken)?;
            (modifiers, each_modifiers, inside)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        let value = match self.peek() == &Token::Assign {
            true => {
                self.bump();
                self.modifier_value()?
            }
            false => None,
        };
        let mut inside = match inner_redeclares_lost() {
            true => Vec::new(),
            false => inside
                .into_iter()
                .map(|r| Redeclare {
                    name: format!("{name}.{}", r.name),
                    ..r
                })
                .collect(),
        };
        let constraint = self.redeclared_constraint()?;
        if let Some(held) = &constraint {
            fill_in(held, &mut modifiers, &mut each_modifiers);
            let below = held.inside.iter().map(|r| Redeclare {
                name: format!("{name}.{}", r.name),
                ..r.clone()
            });
            fill_redeclares(&below.collect::<Vec<_>>(), &mut inside);
        }
        self.opt_string();
        let redeclare = Redeclare {
            name,
            type_name,
            through: None,
            modifiers,
            each_modifiers,
            class_level: false,
            inside: Vec::new(),
            dimensions,
            replaceable,
            variability,
            causality,
            constraint,
        };
        Ok((redeclare, inside, value))
    }

    /// A dotted component reference: `a.b.c`.
    pub(super) fn component_ref(&mut self) -> Result<String, ParseError> {
        let mut name = self.ident("component reference")?;
        while self.peek() == &Token::Dot {
            self.bump();
            name.push('.');
            name.push_str(&self.ident("name after dot")?);
        }
        Ok(name)
    }
}

/// The attributes of a predefined type a redeclaration may write.
const ATTRIBUTES: [&str; 6] = ["start", "fixed", "min", "max", "nominal", "stateSelect"];

/// Whether the attributes a redeclaration among modifiers writes are
/// dropped, `A a(redeclare Real x(start = 6))`:
/// `OXIDELICA_REDECLARED_ATTRIBUTES_LOST=1`, the old reading.
fn redeclared_attributes_lost() -> bool {
    static LOST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOST.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARED_ATTRIBUTES_LOST").is_some())
}

/// Whether a redeclaration written inside the modifiers of another is
/// dropped, as it was: `OXIDELICA_INNER_REDECLARES_LOST`, so that one
/// binary gives both halves of a measurement.
pub(crate) fn inner_redeclares_lost() -> bool {
    std::env::var_os("OXIDELICA_INNER_REDECLARES_LOST").is_some()
}

/// Whether what a class-level redeclaration or a short definition
/// redeclares inside its target is dropped, as it was: `OXIDELICA_CLASS_REDECLARES_LOST`.
pub(crate) fn class_redeclares_lost() -> bool {
    std::env::var_os("OXIDELICA_CLASS_REDECLARES_LOST").is_some()
}
