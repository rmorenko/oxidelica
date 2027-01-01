//! Walking the class tree: every component becomes variables,
//! equations and connections under its instance path.

use super::shapes::*;
use super::*;

/// Instantiate `class` under `prefix` with everything `env` carries.
pub(super) fn instantiate(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    depth: usize,
) -> Result<(), String> {
    crate::work::tick(crate::work::Step::Instantiated);
    // What a body comes to is remembered for as long as one class is
    // being instantiated: the parameter values a body folds with are
    // this class's, and they do not move while it is built.
    let _remembering = inlining::Inlined::open();
    // And on whose behalf a body is inlined: what an alias filled in
    // belongs to the instance that wrote it.
    let _building = super::statements::BuildingInstance::at(prefix);
    // And in which package's terms: a bare type's bounds are asked of it.
    let _package = super::inheritance::BuildingPackage::of(registry, class, prefix);
    if depth > MAX_DEPTH {
        return Err(format!(
            "instantiation deeper than {MAX_DEPTH} levels at `{}` (recursive classes?)",
            class.name
        ));
    }
    // And with which constants, for the classes written inside this one.
    let _model = enclosing_models::BuildingModel::of(registry, class, prefix, env, acc)?;

    // Along the way, not at the end: a model that runs away never
    // reaches the end. Every instantiation is a look, and the cursor
    // means each equation is weighed once however many looks there are.
    super::hold_the_size(acc, &class.name)?;

    let scope = class.name.as_str();
    // A function called in an equation makes its checks every step of
    // the run, and those checks belong to the model. The pass that
    // inlines the call sets them aside; they are taken up here, once
    // this class is done, since here is where there is somewhere to
    // put them.
    let checks_from = checks_mark();
    // Every equation this class puts in is stamped with the instance it
    // belongs to; a class instantiated inside it stamps its own, and
    // this one is put back afterwards.
    let stamped = std::mem::replace(&mut acc.origin, prefix.trim_end_matches('.').to_string());
    // Which instances are classes in their own right. A record is not
    // one - its fields belong to whoever holds it - and the count that
    // asks whether a class balances needs to tell the two apart.
    if class.kind.is_model() {
        acc.instances.insert(acc.origin.clone(), class.name.clone());
    }

    // `inner` declarations of this class and of its bases own the
    // instances that `outer` declarations inside it refer to. They are
    // collected before anything is instantiated, so a base class may
    // refer to an `inner` of the class extending it and the other way
    // round.
    let mut inners = env.inners.clone();
    collect_inners(registry, class, prefix, &mut inners, 0);
    let outers = bind_outers(registry, class, &inners)?;

    // What names mean in this class, before anything is built with
    // them: the redeclarations that reach it, the imports they leave
    // in force, and the text of its `String` parameters.
    let Naming {
        redeclares,
        imports,
        shadow,
        local_texts,
    } = settle_naming(registry, class, prefix, env, acc, &outers)?;
    let _paths = files::Texts::in_view(&local_texts);

    if class.components.iter().any(|c| c.scope == Scope::Inner) {
        settle_the_inner_instances(registry, &inners, acc, &imports, &shadow, env.overrides);
    }

    settle_parameters_early(
        registry, class, prefix, env, acc, &imports, &shadow, &outers,
    );

    // A modifier on the `inner` declaration may name a parameter of the
    // class that declares it - `inner System system(massDynamics =
    // systemMassDynamics)` - and that parameter is only worth something
    // once the round above has settled it. Read before, the shared
    // instance kept no value, and a component written above the `inner`
    // met an `if` on it it could not decide. So the instances are read
    // once more, now that this class's own parameters hold. Kept for
    // measuring: OXIDELICA_NO_INNER_PARAM_MOD=1 skips the second reading.
    if class.components.iter().any(|c| c.scope == Scope::Inner)
        && !std::env::var("OXIDELICA_NO_INNER_PARAM_MOD").is_ok_and(|value| value == "1")
    {
        settle_the_inner_instances(registry, &inners, acc, &imports, &shadow, env.overrides);
    }

    instantiate_bases(
        registry,
        class,
        prefix,
        env,
        acc,
        depth,
        &imports,
        &shadow,
        &outers,
        &inners,
        &redeclares,
    )?;

    // A selective `extends` leaves out named elements of this class:
    // `break f` drops the component and its connections, `break
    // connect(a, b)` drops that one connection. Every break must match
    // something, so what did is tracked and checked at the end.
    let broken = env.broken;
    let broke_something = vec![false; broken.len()];
    let component_broken = |name: &str, hit: &mut [bool]| -> bool {
        let mut out = false;
        for (index, item) in broken.iter().enumerate() {
            if matches!(item, Deselect::Component(f) if f == name) {
                hit[index] = true;
                out = true;
            }
        }
        out
    };

    // What this class's parameters are worth, settled to a fixed
    // point and joined by what the model settled before it.
    // A base class's parameters are this class's too, and a dimension
    // may be written on one of them: `extends TwoPlug` brings `m`, and
    // `parameter Voltage V[m]` is written with it.
    let inherited = inherited_parameters(registry, class, 0);
    let local_consts = settle_parameters(
        registry,
        class,
        prefix,
        env,
        acc,
        &imports,
        &shadow,
        &outers,
        &inherited,
        &local_texts,
        &redeclares,
    );

    let (sizes, sizes_here) = {
        let seen = as_redeclared(class, &imports);
        measure_shapes(
            registry,
            seen.as_ref().unwrap_or(class),
            prefix,
            env,
            acc,
            &local_consts,
        )
    };

    // How much of the growing list of measured arrays has been taken
    // into the table above. Each declaration brings its own, and the
    // one after it may be written with them.
    let taken = 0;
    // The same, for the numbers each declaration turns out to be worth.
    let counted = 0;
    // Which of this class's components are records, and of what: an
    // overloaded operator is chosen by the record its operands are of.
    // What a record-valued variable was given as its value, kept until
    // the array layer is ready to say it: the name, the value, and
    // whether it came already written in this class's terms.
    let record_values: Vec<(String, Expr, bool)> = Vec::new();
    let mut records_here: HashMap<String, String> = HashMap::new();
    collect_records(
        registry,
        class,
        prefix,
        scope,
        &imports,
        &mut records_here,
        0,
    );
    // A record the class declares and something above redeclared is
    // the record it was redeclared to: `extends BaseStack(redeclare
    // CellData cellData)` means the fields of `CellData` while the
    // base is built. Read through the base's own declaration alone,
    // the table said `BaseData`, a record handed whole - `battery(
    // cellData = cellData)` - came apart into the one field that
    // record has, and every field `CellData` adds kept its default:
    // a length of one where the model gave two.
    file_redeclared_records(
        registry,
        &redeclares,
        prefix,
        scope,
        &imports,
        &mut records_here,
    );
    // A modifier arrives written in the terms of the class that
    // supplied it - `Shape s(R = mine)` names a record of the class
    // holding `s`, not of `Shape` - so what that class knows to be a
    // record has to be still in view here. Every class adds what it
    // knows as it is built, and the paths are full ones, so nothing
    // collides.
    acc.records.extend(
        records_here
            .iter()
            .map(|(path, of)| (path.clone(), of.clone())),
    );
    // The same view, for the values handed down to parameter records
    // while this class's components are built. Those are written in
    // the terms of the class that supplied them, so what it knows to
    // be a record has to be in view here too.
    let records_wider_for_fields: HashMap<String, String> = acc
        .records
        .iter()
        .map(|(path, of)| (path.clone(), of.clone()))
        .collect();

    // Every component of this class, in the order it was written.
    let before_components;
    let Built {
        mut taken,
        mut counted,
        record_values,
        mut sizes,
        mut sizes_here,
        mut local_consts,
        mut broke_something,
    } = {
        before_components = acc.equations.len();
        components::instantiate_components(
            registry,
            class,
            prefix,
            env,
            acc,
            depth,
            &imports,
            &shadow,
            &outers,
            &inners,
            &local_texts,
            &inherited,
            &records_wider_for_fields,
            &records_here,
            &redeclares,
            &component_broken,
            Built {
                taken,
                counted,
                record_values,
                sizes,
                sizes_here,
                local_consts,
                broke_something,
            },
        )?
    };
    drop_the_defaults_of_given_records(class, prefix, env, acc, before_components, &record_values);

    // The class's own declarations are in by now, and so are the
    // declarations of everything they hold: an equation may name an
    // array that belongs to a component rather than to this class.
    while taken < acc.sizes.len() {
        let (name, shape) = &acc.sizes[taken];
        if name.starts_with(prefix) {
            sizes_here.insert(name.clone(), shape.clone());
        }
        taken += 1;
    }
    // A `:` length is settled only once the component has a value to
    // read it from, and the answer is filed under the component's full
    // path. What a statement of this class writes is the name this
    // class gave the component, so the same lengths go in again under
    // those names - and the full paths stay, for a statement naming
    // what a component below holds. The shorter names go in second, so
    // a length a value settled wins over one the declaration guessed
    // at.
    sizes.extend(sizes_here.clone());
    for (path, shape) in &sizes_here {
        if let Some(local) = path.strip_prefix(prefix) {
            sizes.insert(local.to_string(), shape.clone());
        }
    }

    // The last declarations' numbers, which the loop above added after
    // its final round.
    while counted < acc.numbers.len() {
        let (name, value) = &acc.numbers[counted];
        local_consts.entry(name.clone()).or_insert(*value);
        counted += 1;
    }

    // Everything the class states outright: its equations, the
    // branches and `when` clauses among them, its connections, and the
    // algorithm sections in between.
    equations::flatten_equations(
        registry,
        class,
        prefix,
        env,
        acc,
        depth,
        &imports,
        &shadow,
        &outers,
        &sizes,
        &sizes_here,
        &local_consts,
        &records_here,
        &record_values,
        &mut broke_something,
    )?;

    // A break that matched nothing is a mistake in the extending class.
    if let Some(index) = broke_something.iter().position(|hit| !hit) {
        return Err(match &broken[index] {
            Deselect::Component(name) => {
                format!("`break {name}` matches nothing in `{}`", class.name)
            }
            Deselect::Connection(a, b) => {
                format!(
                    "`break connect({a}, {b})` matches no connection in `{}`",
                    class.name
                )
            }
        });
    }
    // A check written inside a function body may hold arrays and calls
    // of its own, and working one out can leave another behind, so the
    // taking goes round until nothing is left. What comes out already
    // carries this class's prefix, since the call did.
    let no_loop_vars = HashMap::new();
    loop {
        let taken = checks_taken(checks_from);
        if taken.is_empty() {
            break;
        }
        let shapes = Shapes {
            sizes: &sizes_here,
            loop_vars: &no_loop_vars,
            consts: &local_consts,
            records: &records_here,
        };
        for (condition, message) in taken {
            let condition = expand(&condition, &shapes, registry, scope, &imports, 0)?.scalar()?;
            let check = (condition, message);
            // The same call may be worked out more than once - a
            // parameter settled in one pass and read again in the next
            // - and one check written twice is still one check.
            if !acc.asserts.contains(&check) {
                acc.asserts.push(check);
            }
        }
    }
    acc.origin = stamped;
    Ok(())
}

/// What names mean inside one class: the redeclarations that reach it,
/// the imports in force once they are applied, the component names a
/// wildcard import may not stand in for, and what its `String`
/// parameters are worth.
///
/// This is the opening of `instantiate` moved out whole, so that the
/// walk starts at the walk.
pub(super) struct Naming<'a> {
    pub(super) redeclares: Vec<Redeclare>,
    pub(super) imports: Vec<(String, String)>,
    pub(super) shadow: Vec<&'a str>,
    pub(super) local_texts: HashMap<String, String>,
}

fn settle_naming<'a>(
    registry: &HashMap<&str, &ClassDef>,
    class: &'a ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    outers: &HashMap<String, String>,
) -> Result<Naming<'a>, String> {
    let scope = class.name.as_str();
    // Redeclarations that reach this class: those written here as
    // `redeclare Type name;`, then the ones handed down.
    let mut redeclares = Vec::new();
    // The reader takes the first of a name, and what comes from
    // outside outranks what a body wrote, as it does for the
    // redeclarations of an `extends`: `extends B; redeclare replaceable
    // D a;` left a user's `redeclare E a` unheard.
    // `OXIDELICA_BODY_REDECLARES_FIRST=1` keeps the old order.
    let body_first = std::env::var_os("OXIDELICA_BODY_REDECLARES_FIRST").is_some();
    if !body_first {
        redeclares.extend(env.redeclares.iter().cloned());
    }
    for component in class.components.iter().filter(|c| c.redeclaration) {
        redeclares.push(qualify_redeclare(
            &Redeclare {
                name: component.name.clone(),
                type_name: component.type_name.clone(),
                through: None,
                modifiers: component.modifiers.clone(),
                each_modifiers: component.each_modifiers.clone(),
                class_level: false,
                inside: Vec::new(),
                dimensions: component.dimensions.clone(),
                replaceable: component.replaceable,
                variability: None,
                causality: None,
                constraint: written_constraint(
                    component.constrained_by.as_ref(),
                    component.constraint_gives.as_ref(),
                ),
            },
            registry,
            class,
            prefix,
            outers,
            &[],
        )?);
        // And what its own modifiers redeclare inside it.
        if crate::parser::inner_redeclares_lost() {
            continue;
        }
        for inside in &component.redeclares {
            let mut inside = qualify_redeclare(inside, registry, class, prefix, outers, &[])?;
            inside.name = format!("{}.{}", component.name, inside.name);
            redeclares.push(inside);
        }
    }
    if body_first {
        redeclares.extend(env.redeclares.iter().cloned());
    }

    // Body-level class redeclarations replace aliases of the bases.
    let qualified_values = |written: &[(String, Expr)]| -> Vec<(String, Expr)> {
        let qualified = written.iter().map(|(name, value)| {
            let value = substitute_class_constants(value, registry, scope, &class.imports, &[]);
            (name.clone(), prefix_expr(&value, prefix, outers))
        });
        qualified.collect()
    };
    for alias in class.class_aliases.iter().filter(|a| a.redeclaration) {
        let found = lookup(registry, &alias.target, scope, &class.imports).ok_or_else(|| {
            format!(
                "unknown class `{}` in the redeclaration of `{}`",
                alias.target, alias.name
            )
        })?;
        let through =
            inlining::reached_through(&alias.target, found, registry, scope, &class.imports);
        let constraint = match written_constraint(
            alias.constrained_by.as_ref(),
            Some(&(
                alias.constraint_modifiers.clone(),
                alias.constraint_redeclares.clone(),
            )),
        ) {
            Some(mut held) => {
                held.modifiers = qualified_values(&held.modifiers);
                held.class = lookup(registry, &held.class, scope, &class.imports)
                    .ok_or_else(|| {
                        format!(
                            "unknown constraining class `{}` of `{}`",
                            held.class, alias.name
                        )
                    })?
                    .name
                    .clone();
                held.inside = held
                    .inside
                    .iter()
                    .map(|r| qualify_redeclare(r, registry, class, prefix, outers, &[]))
                    .collect::<Result<_, _>>()?;
                Some(held)
            }
            None => None,
        };
        redeclares.push(Redeclare {
            constraint,
            name: alias.name.clone(),
            type_name: found.name.clone(),
            through,
            // What the redeclaration wrote on its target travels with
            // it: `redeclare function f = g(a = 1)` fills in one of
            // `g`'s inputs and leaves the rest to the call.
            // And a value there names something of this class.
            modifiers: match super::body_values_bare() {
                true => alias.modifiers.clone(),
                false => qualified_values(&alias.modifiers),
            },
            each_modifiers: Vec::new(),
            class_level: true,
            inside: alias
                .redeclares
                .iter()
                .map(|r| qualify_redeclare(r, registry, class, prefix, outers, &[]))
                .collect::<Result<_, _>>()?,
            dimensions: Vec::new(),
            replaceable: alias.replaceable,
            variability: None,
            causality: None,
        });
    }

    // The class's own aliases join its imports, with any redeclarations
    // from outside already applied.
    let imports = effective_imports(registry, class, scope, &redeclares, prefix, outers, 0)?;
    // What a component's class keeps to itself is nobody else's to
    // read. This says nothing about the flat model, so it is asked
    // once per class rather than once per instance.
    if acc.restrictions_checked.insert(class.name.clone()) {
        restrictions::every_base_may_be_one(registry, class)?;
        restrictions::nothing_reaches_inside(registry, class, &imports)?;
        restrictions::every_redeclaration_has_its_element(registry, class, &imports)?;
        restrictions::every_modifier_has_its_element(registry, class, &imports)?;
        restrictions::every_each_has_an_array(registry, class, &imports)?;
        restrictions::every_repeat_is_identical(registry, class)?;
        super::stands_in::every_replacement_is_connected(registry, class, &imports)?;
        super::stands_in::every_default_meets_its_constraint(registry, class, &imports)?;
        restrictions::no_class_kept_back_is_named_from_outside(registry, class, &imports)?;
        restrictions::every_value_is_of_its_kind(registry, class, &imports)?;
        restrictions::no_constant_is_given_a_size(registry, class, &imports)?;
        super::function_rules::every_call_is_lawful(registry, class, &imports)?;
    }
    // Names a wildcard-imported constant may not quietly stand in for:
    // a component of this class outranks anything `import A.*;` opened.
    let shadow: Vec<&str> = class
        .components
        .iter()
        .map(|component| component.name.as_str())
        .collect();

    // What the `String` parameters of this class are worth. A
    // condition may be written on one - `Star star if
    // terminalConnection <> "D"` is how a machine is wired - and
    // strings are otherwise settled at the very end of flattening,
    // long after a condition has to be decided.
    let mut local_texts: HashMap<String, String> = HashMap::new();
    for _ in 0..MAX_DEPTH {
        let mut progress = false;
        for component in class.components.iter().chain(
            inherited_parameters(registry, class, 0)
                .iter()
                .map(|(c, _)| c),
        ) {
            if component.type_name != "String" || local_texts.contains_key(&component.name) {
                continue;
            }
            let handed = env
                .overrides
                .iter()
                .find(|(name, _)| name == &component.name)
                .map(|(_, value)| value.clone());
            // A value handed down is written in the flat names of the
            // class above - `settings.terminalConnection` - and is read
            // against what the class above settled, never against this
            // class's own names.
            let text = if let Some(handed) = handed {
                if std::env::var_os("OXIDELICA_NO_HANDED_TEXTS").is_some() {
                    strings::text_of(&handed, &local_texts, &HashMap::new())
                } else {
                    strings::text_of(&handed, &acc.texts, &HashMap::new())
                }
            } else {
                let Some(said) = component
                    .binding
                    .clone()
                    .or_else(|| component.start.clone())
                else {
                    continue;
                };
                let said = substitute_class_constants(&said, registry, scope, &imports, &shadow);
                strings::text_of(&said, &local_texts, &HashMap::new())
            };
            if let Some(text) = text {
                local_texts.insert(component.name.clone(), text.clone());
                acc.texts
                    .insert(format!("{prefix}{}", component.name), text.clone());
                local_texts.insert(format!("{prefix}{}", component.name), text);
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }

    Ok(Naming {
        redeclares,
        imports,
        shadow,
        local_texts,
    })
}

fn settle_the_inner_instances(
    registry: &HashMap<&str, &ClassDef>,
    inners: &HashMap<String, InnerInstance>,
    acc: &mut Flat,
    imports: &[(String, String)],
    shadow: &[&str],
    overrides: &[(String, Expr)],
) {
    // Kept for measuring the layer against its absence: with the switch
    // set to 1 a modifier written from above through an `extends` is not
    // read, which is how the compiler stood before.
    let ignore_above = std::env::var("OXIDELICA_NO_EXTENDS_INNER").is_ok_and(|value| value == "1");
    let mut named: Vec<(&String, &InnerInstance)> = inners.iter().collect();
    named.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    for (_, instance) in named {
        // What a shared instance's class aliases filled in, under the
        // instance's own path. An `outer` reaches the shared instance
        // from anywhere, and nothing says the reaching component is
        // written after the `inner` one: `User u; inner World world;`
        // is as legal as the other order, and in that order the walk
        // meets `world.accel(...)` before it has ever looked inside
        // `World`. Read then, the table that carries a short
        // definition's filled-in inputs is empty and the call arrives
        // without them. Filling it here makes the answer the same in
        // either order.
        if let Some(shared) = registry.get(instance.class.as_str()) {
            let below = format!("{}.", instance.path);
            let no_outers = HashMap::new();
            let _ = effective_imports(registry, shared, &shared.name, &[], &below, &no_outers, 0);
            // And how long its arrays are, for the same reason. The
            // value a filled-in input carries may name one of them -
            // `g * normalize(n)` names the world's axis - and a shape
            // nothing has measured leaves the call answering with a
            // scalar where a vector was declared.
            let mut shapes: HashMap<String, Vec<i64>> = HashMap::new();
            collect_shapes_given(
                registry,
                shared,
                &acc.const_values,
                &HashMap::new(),
                &[],
                &mut shapes,
                0,
            );
            for (name, shape) in prefixed_sizes(&shapes, &below) {
                if !acc.sizes.iter().any(|(known, _)| known == &name) {
                    acc.sizes.push((name, shape));
                }
            }
        }
        // What this pass has settled here, under the short names the
        // class writes. A shared instance says `massDynamics =
        // energyDynamics` about itself, one parameter reading its
        // neighbour, and the neighbour's value goes into the model's
        // table under a path - never under the bare name the binding
        // asks for. Kept beside, the chain settles in the order it is
        // written, and nothing is copied to hold it.
        let mut settled_here: HashMap<String, f64> = HashMap::new();
        let Some(shared) = registry.get(instance.class.as_str()) else {
            continue;
        };
        for component in &shared.components {
            if !matches!(
                component.variability,
                Variability::Parameter | Variability::Constant
            ) || !component.dimensions.is_empty()
            {
                continue;
            }
            // A modifier the class above wrote through an `extends` -
            // `extends PartialTestModel(system(energyDynamics = ...))` -
            // arrives here among the overrides under the instance's
            // declared name, and it is what the instance holds: it
            // outranks the modifier on the `inner` declaration exactly
            // as an outer modification outranks an inner one anywhere
            // else. Read only from the declaration, the shared instance
            // kept the base's value, and every `outer` reading it
            // settled an `if` the model had turned off.
            let declared_name = instance.path.rsplit('.').next().unwrap_or(&instance.path);
            let from_above = format!("{declared_name}.{}", component.name);
            let above = (!ignore_above)
                .then(|| overrides.iter().find(|(name, _)| *name == from_above))
                .flatten();
            let written = above
                .or_else(|| {
                    instance
                        .modifiers
                        .iter()
                        .find(|(name, _)| name == &component.name)
                })
                .map(|(_, value)| value.clone())
                .or_else(|| component.binding.clone())
                .or_else(|| component.start.clone());
            let Some(written) = written else { continue };
            let written =
                substitute_class_constants(&written, registry, &shared.name, imports, shadow);
            let Some(value) = const_eval(&written, &acc.const_values)
                .or_else(|| const_eval(&written, &settled_here))
            else {
                continue;
            };
            settled_here.insert(component.name.clone(), value);
            acc.const_values
                .insert(format!("{}.{}", instance.path, component.name), value);
        }
    }
}

/// What this class's own parameters are worth before its bases are
/// built, for the bases that are given values written down here.
///
/// Moved out of `instantiate` unchanged.
#[expect(clippy::too_many_arguments)]
fn settle_parameters_early(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
) {
    let scope = class.name.as_str();
    // A base's parameter may be given a value this class declares:
    // `extends MIMO(final nin = m)` with `m` written below the
    // `extends`, which is how the standard library gives a block as
    // many inputs as it has phases. The bases are instantiated first,
    // so what this class says about itself has to be worth something
    // before that happens. Only what folds on its own is settled here;
    // anything that needs a base's value waits for the round below.
    let mut settled_early: Vec<String> = Vec::new();
    loop {
        let mut progress = false;
        for component in &class.components {
            let named = format!("{prefix}{}", component.name);
            if !matches!(
                component.variability,
                Variability::Parameter | Variability::Constant
            ) || settled_early.contains(&named)
            {
                continue;
            }
            let binding = env
                .overrides
                .iter()
                .find(|(n, _)| n == &component.name)
                .map(|(_, e)| e.clone())
                .or_else(|| {
                    // A parameter given no value but a `start` takes
                    // the `start`: that is what a parameter's start
                    // is for. The machine library switches a thermal
                    // port on with `parameter Boolean
                    // useDamperCage(start=true)` and nothing else,
                    // and a component's condition reading that name
                    // has to find a value behind it.
                    component
                        .binding
                        .as_ref()
                        .or(component.start.as_ref())
                        .map(|e| {
                            let e = substitute_class_constants(e, registry, scope, imports, shadow);
                            prefix_expr(&e, prefix, outers)
                        })
                });
            let Some(binding) = binding else { continue };
            // What has settled is already in the model's table, so the
            // table is what the next one is read against - copying it
            // per declaration would cost more than the whole round.
            if let Some(value) = const_eval(&binding, &acc.const_values) {
                settled_early.push(named.clone());
                acc.const_values.insert(named.clone(), value);
                acc.numbers.push((named, value));
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
}

/// The classes this one extends, merged in under the same prefix
/// before anything it declares itself.
///
/// Moved out of `instantiate` unchanged.
#[expect(clippy::too_many_arguments)]
fn instantiate_bases(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    depth: usize,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
    inners: &HashMap<String, InnerInstance>,
    redeclares: &[Redeclare],
) -> Result<(), String> {
    let scope = class.name.as_str();
    let constrained = super::stands_in::given_by_the_package(registry, class)?;
    // Bases first, with their modifiers (already parent-scoped).
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0).ok_or_else(|| {
                format!(
                    "`{}` redeclares `{}` by extending it, and no base of `{}` declares one",
                    class.name,
                    extend.base,
                    class.name.rsplit_once('.').map_or("", |(head, _)| head)
                )
            })?,
            false => lookup(registry, &extend.base, scope, imports)
                .ok_or_else(|| format!("unknown base class `{}`", extend.base))?,
        };
        // A class reached by more than one path of a diamond is one
        // class: `Shape` extends both the animation shape and the
        // partial shape that one is built on, and what they share is
        // shared rather than doubled. Merging it twice would give the
        // instance two of every variable its base declares and two of
        // every equation.
        if !acc.extended.insert((prefix.to_string(), base.name.clone())) {
            let written = extend.modifiers.iter().map(|(name, value)| {
                let value = substitute_class_constants(value, registry, scope, imports, shadow);
                (name.clone(), prefix_expr(&value, prefix, outers))
            });
            let second: Vec<_> = env.overrides.iter().cloned().chain(written).collect();
            let key = (prefix.to_string(), base.name.clone());
            if let Some(first) = acc.extended_with.get(&key) {
                both_paths_agree(registry, base, first, &second, &acc.const_values)
                    .map_err(|why| format!("`{}` {why}", class.name))?;
            }
            continue;
        }
        let mut base_redeclares = Vec::new();
        for redeclare in &extend.redeclares {
            base_redeclares.push(qualify_redeclare(
                redeclare,
                registry,
                class,
                prefix,
                outers,
                &[],
            )?);
        }
        // `redeclare model extends C(k = 3) end C;` written beside this
        // `extends` replaces the base's `C` for everything the base
        // declares as well: a `C c` the base holds is the extended
        // class, not the one the base wrote. The nested class says so
        // only by its name and its `from_base` extends, so it is handed
        // down here as the class-level redeclaration it stands for.
        if !class_extension_off() {
            for short in &class.class_extensions {
                let short = short.as_str();
                if base_redeclares
                    .iter()
                    .any(|r: &Redeclare| r.class_level && r.name == short)
                {
                    continue;
                }
                base_redeclares.push(Redeclare {
                    name: short.to_string(),
                    type_name: format!("{}.{short}", class.name),
                    through: None,
                    modifiers: Vec::new(),
                    each_modifiers: Vec::new(),
                    class_level: true,
                    inside: Vec::new(),
                    dimensions: Vec::new(),
                    // Whether the body said `replaceable` is not
                    // recorded, so nothing is judged by it.
                    replaceable: true,
                    constraint: None,
                    variability: None,
                    causality: None,
                });
            }
        }
        let own_redeclares = base_redeclares.clone();
        // What came down from the site outranks what this `extends`
        // says, as any modification from outside outranks the one
        // written inside: a pump hands its monitor `redeclare package
        // Medium = Medium`, and the monitor's `extends Base(redeclare
        // replaceable package Medium = PartialTwoPhaseMedium)` only
        // narrows what may be put there. Read first, the narrowing
        // won, and the state the base declares took the interface's
        // fields - the density a monitor reads was a name nothing
        // declared. The reader takes the first of a name, so the
        // site's go first. `OXIDELICA_EXTENDS_REDECLARE_FIRST` keeps
        // the old order for measuring one binary against itself.
        match extends_redeclare_first() {
            true => base_redeclares.extend(redeclares.iter().cloned()),
            false => {
                base_redeclares = redeclares.to_vec();
                base_redeclares.extend(own_redeclares.iter().cloned());
            }
        }
        // What the values handed down name, measured here where those
        // names still mean something.
        let mut handed_shapes: HashMap<String, Vec<i64>> = HashMap::new();
        // A length written as a parameter of this very class - `Real
        // T_ref[m]` beside `parameter Integer m` - is a short name,
        // while the table of settled numbers knows it by the full
        // path it has in the model. The numbers of this class are
        // offered under the names its own declarations use, so a
        // length like that can be measured at all.
        let mut here: HashMap<String, f64> = acc
            .const_values
            .iter()
            .filter_map(|(named, value)| {
                let short = named.strip_prefix(prefix)?;
                match short.contains('.') {
                    true => None,
                    false => Some((short.to_string(), *value)),
                }
            })
            .collect();
        // A number this class was handed as the name of a parameter of
        // the class holding it: a heat exchanger declares `Pipe
        // pipe_1(n = nNodes)`, and what reaches the pipe is `n =
        // hx.nNodes`, a full path whose number settled one floor up.
        // The pipe's own table has not heard of `n` yet, so a length
        // written `dxs[n]` beside the `extends` went unmeasured and the
        // value handed to the base came back whole. Read by its full
        // name, the number is the one the holder already settled.
        if handed_names_open() {
            for (name, value) in env.overrides {
                if name.contains('.') || here.contains_key(name) {
                    continue;
                }
                if let Some(number) = const_eval(value, &acc.const_values) {
                    here.insert(name.clone(), number);
                }
            }
        }
        // The arrays of the class doing the extending, under the short
        // names its own declarations use. A modifier handed to a base
        // is written where this class stands - a table block is given
        // `table = {{Ptable[j], ...} for j in 1:size(Ptable, 1)}`, and
        // `Ptable` is a parameter of the model, not of the base. The
        // base has never heard the name, so the length has to travel
        // with the modifier or the value cannot be built at all.
        for (named, shape) in &acc.sizes {
            // Under the short name the modifier writes. A value handed
            // to a base is written where the extending class stands,
            // so what it names are that class's own declarations: at
            // the top of a model those carry no prefix at all, and one
            // instance down they carry the instance's. Either way it
            // is the last piece that the modifier says.
            let short = named.strip_prefix(prefix).unwrap_or(named);
            if short.contains('.') {
                continue;
            }
            handed_shapes
                .entry(short.to_string())
                .or_insert_with(|| shape.clone());
        }
        collect_shapes_given(
            registry,
            class,
            &here,
            &HashMap::new(),
            env.overrides,
            &mut handed_shapes,
            0,
        );
        // What the modifiers this `extends` carries name below a
        // sibling component - `final idq_rs = airGap.i_rs` - measured
        // where those names still mean something. Only the members
        // actually named are looked up.
        let named_below: Vec<(String, Expr)> = extend
            .modifiers
            .iter()
            .map(|(n, e)| {
                let e = substitute_class_constants(e, registry, scope, imports, shadow);
                (n.clone(), prefix_expr(&e, "", outers))
            })
            .collect();
        collect_member_shapes_named(registry, class, &here, &named_below, &mut handed_shapes);
        let handed_shapes = prefixed_sizes(&handed_shapes, prefix);
        // A value handed to a base is written where this class stands,
        // and may ask how long an array of this class is: a table
        // block says `extends MO(final nout = size(columns, 1))` about
        // itself. The base is instantiated next and has never heard of
        // `columns`, so the question is answered here, where the
        // shapes were just measured - which is where the language says
        // a modifier is worked out anyway.
        // What the site wrote outranks what this class's own `extends`
        // says: a record declared `smpmData(useDamperCage = false)`
        // means false, whatever the base it extends says about that
        // field. Both end up in this list and the reader takes the
        // first of the two, so the site's go first.
        let in_the_body: Vec<(String, Expr)> = values_of_body_redeclares(class)
            .into_iter()
            .map(|(name, value)| {
                let value = substitute_class_constants(&value, registry, scope, imports, shadow);
                (name, prefix_expr(&value, prefix, outers))
            })
            .collect();
        let mods: Vec<(String, Expr)> = env
            .overrides
            .iter()
            .cloned()
            .chain(in_the_body.iter().cloned())
            .chain(extend.modifiers.iter().map(|(n, e)| {
                let e = substitute_class_constants(e, registry, scope, imports, shadow);
                let e = prefix_expr(&e, prefix, outers);
                (n.clone(), measured_sizes(&e, &handed_shapes, &here))
            }))
            .chain(constrained.iter().cloned())
            .collect();
        // What this class was itself handed travels on to its bases,
        // on the sizing channel alone. A model hands a table down
        // through three layers of partial classes before it reaches
        // the block that declares the `:`, and a length dropped at
        // the first layer is a length the last one cannot ask anybody
        // for.
        let mut sizing_shapes: HashMap<String, Vec<i64>> = handed_shapes.clone();
        for (name, shape) in env.sizing_shapes {
            let short = name.strip_prefix(prefix).unwrap_or(name);
            if short.contains('.') {
                continue;
            }
            sizing_shapes
                .entry(format!("{prefix}{short}"))
                .or_insert_with(|| shape.clone());
        }
        // The same for the lengths a value handed to the base reads
        // further down than the base itself: `extends Machine(
        // powerBalance(final powerRotor = activePower(vr, ir)))` is
        // read inside `powerBalance`, which sees the lengths of the
        // class above it and not those of this one, where `vr` is
        // declared. Without them the array of records reached the
        // body with no length and `size(vr, 1)` counted its fields.
        // The value may ride inside a redeclaration as well - that is
        // where the machine writes it - so those modifiers are read
        // too. Nothing is gathered where this class measured nothing
        // to carry, which is most of them.
        let outer_widened = match handed_shapes.is_empty() {
            true => None,
            false => {
                let asked: Vec<(String, Expr)> = mods
                    .iter()
                    .cloned()
                    .chain(
                        own_redeclares
                            .iter()
                            .flat_map(|redeclare| redeclare.modifiers.iter().cloned()),
                    )
                    .collect();
                components::writers_lengths_carried(env.outer_sizes, &handed_shapes, &asked)
            }
        };
        let base_env = Env {
            overrides: &mods,
            handed_shapes: &handed_shapes,
            sizing_shapes: &sizing_shapes,
            outer_sizes: outer_widened.as_ref().unwrap_or(env.outer_sizes),
            redeclares: &base_redeclares,
            inners,
            broken: &extend.broken,
            inside_a_parameter: env.inside_a_parameter,
        };
        let _asked = match extend.from_base {
            true => None,
            false => inlining::AskedAs::extending(&extend.base, base, registry, scope, imports),
        };
        instantiate(registry, base, prefix, &base_env, acc, depth + 1)?;
        if !paths_unheld() {
            let key = (prefix.to_string(), base.name.clone());
            acc.extended_with.insert(key, mods);
        }
    }

    Ok(())
}

/// What the redeclarations in the body of a class write on the elements
/// of its bases: `extends A; redeclare Real x(start = 1) = 6;`. The type
/// was taken and the value dropped, and `x` kept what the base says.
/// `OXIDELICA_BODY_REDECLARED_VALUES_LOST=1` gives the old reading back.
fn values_of_body_redeclares(class: &ClassDef) -> Vec<(String, Expr)> {
    static LOST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *LOST.get_or_init(|| std::env::var_os("OXIDELICA_BODY_REDECLARED_VALUES_LOST").is_some()) {
        return Vec::new();
    }
    let mut written = Vec::new();
    for held in class.components.iter().filter(|held| held.redeclaration) {
        let fixed = held.fixed.map(Expr::Bool).or(held.fixed_expr.clone());
        for (attribute, value) in [
            ("", held.binding.clone()),
            (".start", held.start.clone()),
            (".fixed", fixed),
            (".min", held.min.clone()),
            (".max", held.max.clone()),
            (".nominal", held.nominal.clone()),
        ] {
            if let Some(value) = value {
                written.push((format!("{}{attribute}", held.name), value));
            }
        }
    }
    written
}

/// Whether the fields of a record given a value whole keep the equations
/// of their own defaults: `OXIDELICA_RECORD_DEFAULTS_STAND=1`, the old
/// reading.
fn record_defaults_stand() -> bool {
    static STAND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STAND.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_DEFAULTS_STAND").is_some())
}

/// Take away what the fields of a record declare for themselves, where
/// the record is given a value whole.
///
/// `record C Real x; Real w = 4; end C;` and `C p = C(6, 5)` settle
/// `p.w` once, by the value: the default is for a record given none. Both
/// were written out, and the model had one equation too many. A field a
/// modifier writes keeps its equation, and the count goes on refusing it.
fn drop_the_defaults_of_given_records(
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    from: usize,
    given: &[(String, Expr, bool)],
) {
    if given.is_empty() || record_defaults_stand() {
        return;
    }
    let reaches = |written: &str, field: &str| {
        field
            .strip_prefix(written)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let added = acc.equations.split_off(from);
    acc.equations.extend(added.into_iter().filter(|equation| {
        let Expr::Ref(path) = &equation.lhs else {
            return true;
        };
        let Some((element, field)) = path
            .strip_prefix(prefix)
            .and_then(|local| local.split_once('.'))
        else {
            return true;
        };
        let name = element.split('[').next().unwrap_or(element);
        if !given.iter().any(|(record, _, _)| record == name) {
            return true;
        }
        let on_the_declaration = class
            .components
            .iter()
            .filter(|c| c.name == name)
            .flat_map(|c| &c.modifiers)
            .any(|(written, _)| reaches(written, field));
        let from_outside = env.overrides.iter().any(|(written, _)| {
            written
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|written| reaches(written, field))
        });
        on_the_declaration || from_outside
    }));
}

/// Whether a base reached by two paths keeps what the first wrote on it,
/// whatever the second says: `OXIDELICA_BASE_PATHS_UNHELD=1`, the old
/// reading.
fn paths_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_BASE_PATHS_UNHELD").is_some())
}

/// Refuse a base that two `extends` bring with different values.
///
/// An element inherited twice is one element only where both are
/// identical (7.1). `extends A(k = 6); extends A(k = 3);` kept the first
/// and said nothing of the second. Judged only where both values are
/// known: one that is not says nothing.
fn both_paths_agree(
    registry: &HashMap<&str, &ClassDef>,
    base: &ClassDef,
    first: &[(String, Expr)],
    second: &[(String, Expr)],
    known: &HashMap<String, f64>,
) -> Result<(), String> {
    let given = |list: &[(String, Expr)], name: &str| {
        let (_, value) = list.iter().find(|(written, _)| written == name)?;
        const_eval(value, known)
    };
    let written = |list: &[(String, Expr)], name: &str| list.iter().any(|(held, _)| held == name);
    let mut declared: Option<Vec<Component>> = None;
    for (name, _) in first.iter().chain(second) {
        let same = || -> Option<bool> {
            let (one, other) = (written(first, name), written(second, name));
            if one && other {
                return Some(given(first, name)? == given(second, name)?);
            }
            None
        };
        if same() == Some(true) {
            continue;
        }
        let held = declared
            .get_or_insert_with(|| super::inlining::with_inherited_components(base, registry))
            .iter()
            .find(|c| c.name == name.split('.').next().unwrap_or(name));
        let Some(held) = held else { continue };
        // The path that writes nothing leaves the declaration's value.
        let default = || match name.contains('.') {
            true => None,
            false => const_eval(held.binding.as_ref()?, known),
        };
        let value = |list: &[(String, Expr)]| match written(list, name) {
            true => given(list, name),
            false => default(),
        };
        if let (Some(one), Some(other)) = (value(first), value(second)) {
            if one != other {
                return Err(format!(
                    "inherits `{name}` of `{}` twice, as {one} and as {other}, and an element \
                     inherited twice has to be the same both times",
                    base.name
                ));
            }
        }
    }
    Ok(())
}

/// What every parameter in view is worth, run to a fixed point: this
/// class's own declarations and the ones its bases hand down, then the
/// same values under the instance path and everything the model has
/// settled so far.
///
/// Moved out of `instantiate` unchanged.
/// Every `String` name of an expression put back as the text it
/// stands for.
///
/// A parameter worked out by a function may be handed one - a table
/// block asks `findLast(fileName, ".csv")` what kind of file it was
/// given - and a name is nothing a body can measure. What each string
/// is worth is known where the class is instantiated, so it is put in
/// before the call is inlined.
pub(super) fn substitute_texts(expr: &Expr, texts: &HashMap<String, String>) -> Expr {
    if let Expr::Ref(name) = expr {
        if let Some(text) = texts.get(name) {
            return Expr::Str(text.clone());
        }
    }
    expr.map_children(&mut |child| substitute_texts(child, texts))
}

/// Settle the fields of a parameter record, by name.
///
/// `parameter SmpmData smpmData` holds `useDamperCage`, and a machine
/// beside it is written `smpm(useDamperCage = smpmData.useDamperCage)`,
/// one of a dozen fields an example hands over that way. Reached in
/// declaration order the record may come after what reads it, and
/// then the name is live but looks dead: the condition it decides has
/// nothing to decide by, and the same model with the two declarations
/// swapped works. So the fields are settled in the parameter round,
/// which turns until nothing moves.
///
/// What the model wrote on the declaration beats what the record
/// declares, the way a modifier always does. Arrays of records are
/// left alone - each element would need its own name - and a field
/// that is itself a record is settled the same way, one level at a
/// time as the rounds come.
#[expect(clippy::too_many_arguments)]
fn fields_of_a_record(
    component: &Component,
    from_extends: Option<&Expr>,
    whole: Option<&Expr>,
    site: &[(String, Expr)],
    redeclares: &[Redeclare],
    extended: &[Extend],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    prefix: &str,
    outers: &HashMap<String, String>,
    env: &mut HashMap<String, f64>,
    local_consts: &mut HashMap<String, f64>,
    acc: &mut Flat,
) -> bool {
    if !component.dimensions.is_empty() || (from_extends.is_some() && whole.is_none()) {
        return false;
    }
    // A record the site redeclared is the site's record, not the
    // interface's: `extends BaseCell(redeclare CellData cellData)`
    // means the fields of `CellData`, and read through the base's own
    // declaration there are none of them at all.
    let declared = redeclares
        .iter()
        .find(|r| !r.class_level && r.name == component.name)
        .map_or(component.type_name.as_str(), |r| r.type_name.as_str());
    let declared = extended
        .iter()
        .flat_map(|extend| extend.redeclares.iter())
        .find(|r| !r.class_level && r.name == component.name)
        .map_or(declared, |r| r.type_name.as_str());
    let Some(record) = lookup(registry, declared, scope, imports) else {
        return false;
    };
    if record.kind != ClassKind::Record {
        return false;
    }
    // And the fields it inherits: the machine records of the library
    // are three deep - `SM_PermanentMagnetData` extends
    // `SM_ReluctanceRotorData` extends `InductionMachineData` - and
    // `useDamperCage` is declared at the middle one. Read from the
    // record's own components alone, such a field is never offered
    // here at all, and everything written on it waits for ever.
    let held = super::inlining::with_inherited_components(record, registry);
    let mut moved = false;
    for field in &held {
        if !matches!(
            field.variability,
            Variability::Parameter | Variability::Constant
        ) {
            continue;
        }
        let named = format!("{}.{}", component.name, field.name);
        if local_consts.contains_key(&named) {
            continue;
        }
        // What the model wrote on the declaration, else what the
        // record says of itself.
        //
        // And before both, what the site above wrote on the field by
        // its dotted name: `parameter Data d(f(P = 180))` with `Data`
        // extending a record that declares `Inner f(P = 0)` hands this
        // class `f.P = 180`, and the outer modifier is the louder one.
        // Read the other way round, `d.f.P` settled to the inner zero
        // after it had settled to 180, and every parameter bound to it
        // took the zero: the machines' `frictionParameters(PRef = 180)`
        // chose the branch for no friction at all.
        let dotted = format!("{}.{}", component.name, field.name);
        let written = site
            .iter()
            .find(|(name, _)| {
                *name == dotted && std::env::var_os("OXIDELICA_NO_SITE_FIELD").is_none()
            })
            .map(|(_, value)| (value.clone(), true))
            .or_else(|| {
                component
                    .modifiers
                    .iter()
                    .find(|(name, _)| name == &field.name)
                    .map(|(_, value)| (value.clone(), false))
            })
            // A record given a value as a whole - `cell(cellData =
            // cellData)` - says what every one of its fields is
            // worth, and says it louder than the record's own
            // defaults: the site wrote the value. Read field by
            // field off the name the value is, since that record's
            // own fields have already been settled under it.
            .or_else(|| whole_field(whole, &field.name).map(|value| (value, true)))
            .or_else(|| field.binding.clone().map(|value| (value, false)))
            .or_else(|| field.start.clone().map(|value| (value, false)));
        let Some((written, from_site)) = written else {
            continue;
        };
        // A value handed in by the site is written in the site's
        // terms and is already a path of the flat model: prefixing it
        // again would turn the record it names into the very record
        // being settled, which is a name bound to itself.
        let written = match from_site {
            true => written,
            false => {
                let written = substitute_class_constants(&written, registry, scope, imports, &[]);
                prefix_expr(&written, prefix, outers)
            }
        };
        let Some(value) = const_eval(&written, env) else {
            continue;
        };
        local_consts.insert(named.clone(), value);
        env.insert(named.clone(), value);
        let flat = format!("{prefix}{named}");
        env.insert(flat.clone(), value);
        acc.const_values.insert(flat, value);
        moved = true;
    }
    moved
}

/// The name a field of a record bound whole is written on.
///
/// A record handed another record outright - `cell(cellData =
/// cellData)` - gives each of its fields the value of the same field
/// of that one, and only where the value is a plain name: anything
/// else is a constructor or arithmetic, whose fields are read
/// elsewhere, and guessing at them here would put a wrong number
/// where a refusal is owed.
fn whole_field(whole: Option<&Expr>, field: &str) -> Option<Expr> {
    match whole? {
        Expr::Ref(named) => Some(Expr::Ref(format!("{named}.{field}"))),
        _ => None,
    }
}

#[expect(clippy::too_many_arguments)]
fn settle_parameters(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
    inherited: &[(Component, Option<Expr>)],
    local_texts: &HashMap<String, String>,
    redeclares: &[Redeclare],
) -> HashMap<String, f64> {
    let scope = class.name.as_str();
    // Parameter values of this class, resolved to numbers where
    // possible: array dimensions and loop bounds are compile-time
    // constants and must come from here.
    let mut local_consts: HashMap<String, f64> = HashMap::new();
    // What the `extends` clause said about a base parameter comes with
    // the parameter.
    let env_overrides = env.overrides;
    // What every declaration is read against: the model's numbers and
    // this class's own. The round keeps it up itself - every value it
    // settles goes in here as well as into the two tables it is
    // settling - so it is built once for all the rounds rather than
    // once each. A class with a thousand numbers below it copied them
    // per round for nothing.
    let mut env = acc.const_values.clone();
    env.extend(local_consts.iter().map(|(k, v)| (k.clone(), *v)));
    // What this class's arrays are shaped like, as far as the numbers
    // settled so far can say. A value handed down by an `extends` may
    // ask after one of them, and the round after this sees whatever
    // settled in this one - so it is gathered again only where a round
    // settled something, since nothing else can have changed a shape.
    //
    // Measured rather than assumed: a second round almost never
    // happens, so this saves less than the noise between two runs of
    // the same build. It is kept because the work it removes is work
    // that cannot be needed, not because the clock showed it.
    let mut shapes_here: HashMap<String, Vec<i64>> = HashMap::new();
    let seen_class = as_redeclared(class, imports);
    let measured_class = seen_class.as_ref().unwrap_or(class);
    let gather = |shapes_here: &mut HashMap<String, Vec<i64>>,
                  local_consts: &HashMap<String, f64>| {
        shapes_here.clear();
        collect_shapes_given(
            registry,
            measured_class,
            local_consts,
            &HashMap::new(),
            env_overrides,
            shapes_here,
            0,
        );
    };
    gather(&mut shapes_here, &local_consts);
    loop {
        let mut progress = false;
        for (component, from_extends) in class
            .components
            .iter()
            .map(|component| (component, None))
            .chain(
                inherited
                    .iter()
                    .map(|(component, value)| (component, value.as_ref())),
            )
        {
            if !matches!(
                component.variability,
                Variability::Parameter | Variability::Constant
            ) {
                continue;
            }
            // A parameter record hands its fields out by name:
            // `smpmData.useDamperCage` is what an example writes on
            // the machine, and the machine passes it down to the
            // condition of a heat port. The fields have to be settled
            // in this round rather than when the record is reached in
            // declaration order, or a record declared after what uses
            // it leaves a live name looking dead - and the same model
            // written the other way round works, which is no way for
            // a compiler to behave.
            if fields_of_a_record(
                component,
                from_extends,
                env_overrides
                    .iter()
                    .find(|(n, _)| n == &component.name)
                    .map(|(_, e)| e),
                env_overrides,
                redeclares,
                &class.extends,
                registry,
                scope,
                imports,
                prefix,
                outers,
                &mut env,
                &mut local_consts,
                acc,
            ) {
                progress = true;
            }
            if local_consts.contains_key(&component.name) {
                continue;
            }
            let binding = env_overrides
                .iter()
                .find(|(n, _)| n == &component.name)
                .map(|(_, e)| e.clone())
                // A value the `extends` handed down may ask how long
                // an array of this class is - `extends MO(final n =
                // size(cols, 1))` - and the shapes measured so far are
                // what answers it. The base was handed the same value
                // already folded; this is the same parameter seen from
                // the class that wrote it.
                .or_else(|| from_extends.map(|e| measured_sizes(e, &shapes_here, &local_consts)))
                .or_else(|| {
                    component
                        .binding
                        .as_ref()
                        .or(component.start.as_ref())
                        .map(|e| {
                            let e = substitute_class_constants(e, registry, scope, imports, shadow);
                            prefix_expr(&e, prefix, outers)
                        })
                });
            let Some(expr) = binding else { continue };
            // A parameter may be worked out by a function - the
            // standard library counts the base systems of an m-phase
            // winding that way - and a call is not something arithmetic
            // alone can fold, so the call is inlined first. Anything
            // the inlining will not do leaves the parameter for a
            // later round, or for no round at all.
            // A call may be handed a `String` parameter of this class
            // - `findLast(fileName, ".csv")` is how a table block
            // decides what kind of file it was given - and a name is
            // not something the body can measure. What each string is
            // worth is known here, so it is put in before the call is
            // inlined.
            let expr = substitute_texts(&expr, local_texts);
            // A parameter wants a digit and nothing else, which is
            // what lets an interface constant be answered from the
            // medium the body was reached by: the number it settles to
            // is read by the run, not by the dimensional layer.
            let _settling = constants::SettlingParameter::now();
            let aside = checks_mark();
            let settled = const_eval(&expr, &env).or_else(|| {
                let inlined = resolve(
                    &expr,
                    &HashMap::new(),
                    &env,
                    &HashMap::new(),
                    registry,
                    scope,
                    imports,
                    0,
                )
                .ok()?;
                // What the body worked out of the strings it was
                // handed folds to a number here, the way a condition
                // written on strings does.
                const_eval(&inlined, &env).or_else(|| {
                    let folded = strings::fold(&inlined, local_texts, &env).ok()?;
                    const_eval(&folded, &env)
                })
            });
            // A settling that came to nothing keeps nothing either. The
            // body it entered set its checks aside in the spelling of
            // that entry - a record handed in whole, `c.a > 0` - and
            // the parameter is built later by another road, which
            // makes the checks again in its own terms. Left on the
            // pile, the first spelling reaches the run as a name
            // nothing declares.
            if settled.is_none()
                && std::env::var_os("OXIDELICA_KEEP_FAILED_SETTLING_CHECKS").is_none()
            {
                checks_rewind(aside);
            }
            if let Some(value) = settled {
                local_consts.insert(component.name.clone(), value);
                inlining::Inlined::forget();
                env.insert(component.name.clone(), value);
                let named = format!("{prefix}{}", component.name);
                env.insert(named.clone(), value);
                acc.const_values.insert(named, value);
                progress = true;
            }
        }
        if !progress {
            break;
        }
        // A value settled in this round may be a length in the next.
        gather(&mut shapes_here, &local_consts);
    }

    // The same values under the instance path. A declaration's own
    // value is written in the terms of this class and then prefixed -
    // `fill(1, m)` becomes `fill(1, b.m)` - so whatever asks what it
    // comes to has to find the parameter under either name.
    if !prefix.is_empty() {
        for (name, value) in local_consts.clone() {
            local_consts.insert(format!("{prefix}{name}"), value);
            inlining::Inlined::forget();
        }
    }
    // And every parameter the model has settled so far, by its full
    // path. Two things need them. A base of this class may have
    // settled one before another base was reached - `extends
    // ConditionalHeatPort(T = fill(293.15, m))` is written in a class
    // whose `m` comes from a base of its own. And a modifier handed
    // down is written in the terms of the class that wrote it, so a
    // child asked to make sense of `1:drawn.n` has to know what
    // `drawn.n` is, and `drawn` is not below it but above. The names
    // are full paths, so nothing here can be mistaken for anything
    // else; what this class says itself still wins.
    //
    // Except that a bare name in that table is a parameter of the top
    // of the model, and a class one floor down that declares a name of
    // the same spelling means its own. Where its own did not settle
    // here, the top's took the place: `extends B(port(mr = mr))` with
    // `parameter Integer mr = m` waiting on the base measured the port
    // against the model's `mr = 5`, and a slip-ring machine's rotor
    // collector came out five wide where it is three. A name this class
    // declares and could not settle stays unsettled, which is asked
    // again later; the top's number is a wrong one settled for good.
    // `OXIDELICA_ROOT_NAMES_SHADOW` keeps the old reading.
    let declares = |name: &str| {
        class
            .components
            .iter()
            .chain(inherited.iter().map(|(component, _)| component))
            .any(|component| component.name == name)
    };
    let shadow_open =
        !prefix.is_empty() && std::env::var_os("OXIDELICA_ROOT_NAMES_SHADOW").is_none();
    for (name, value) in &acc.const_values {
        if shadow_open && !name.contains('.') && declares(name) {
            continue;
        }
        if !local_consts.contains_key(name) {
            local_consts.insert(name.clone(), *value);
            inlining::Inlined::forget();
        }
    }

    local_consts
}

/// The class as its arrays are to be measured: with the names its
/// redeclarations made rather than the ones it declared.
///
/// A length written `x[Medium.nX]` is read against `Medium`, and which
/// package that is was decided by whoever redeclared it. The elements
/// were always built with the redeclared one; the shapes the parameters
/// settle against were measured with the class's own imports, so
/// `Medium` there was the declared default. `SimpleNaturalGas` built a
/// six-element `X_start` and measured it as two long, and `size(x, 1)`
/// answered two - a wrong number, given without a word. Where the
/// redeclarations changed nothing the class itself is used, so the
/// common case clones nothing. `OXIDELICA_SHAPES_DECLARED=1` keeps the
/// old reading, so that one binary gives both halves of a measurement.
fn as_redeclared(class: &ClassDef, imports: &[(String, String)]) -> Option<ClassDef> {
    if class.imports.as_slice() == imports
        || std::env::var_os("OXIDELICA_SHAPES_DECLARED").is_some()
    {
        return None;
    }
    let mut seen = class.clone();
    seen.imports = imports.to_vec();
    Some(seen)
}

/// What every array of this class is shaped like, as far as the
/// settled numbers can say - by the class's own names and by the
/// instance path - with this class's constant arrays offered to the
/// model for its components to read.
///
/// Moved out of `instantiate` unchanged.
///
/// The class is the one seen through its redeclarations: see
/// [`as_redeclared`].
fn measure_shapes(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    local_consts: &HashMap<String, f64>,
) -> (HashMap<String, Vec<i64>>, HashMap<String, Vec<i64>>) {
    // What each array component of this class - and of its bases - is
    // shaped like, so a value may name one as a whole.
    let mut sizes: HashMap<String, Vec<i64>> = HashMap::new();
    collect_shapes_given(
        registry,
        class,
        local_consts,
        &HashMap::new(),
        env.overrides,
        &mut sizes,
        0,
    );
    let sizes_here = prefixed_sizes(&sizes, prefix);
    // A constant array of this class is measured here and never
    // reaches the loop below, which builds the elements of what the
    // model holds: a constant has no elements to build. But a value
    // handed to a component may name one - a table block is given
    // `table = Lin`, one of three curves the class keeps - and the
    // component is instantiated with the shapes gathered so far.
    //
    // Only the constants are offered, and only those nothing else has
    // measured. Offering every shape this class knows put entries in
    // front of the ones the components measure for themselves, and
    // seventeen models were refused for it.
    let constants_here: Vec<String> = class
        .components
        .iter()
        .filter(|c| c.variability == Variability::Constant && !c.dimensions.is_empty())
        .map(|c| format!("{prefix}{}", c.name))
        .collect();
    for name in constants_here {
        if acc.sizes.iter().any(|(known, _)| known == &name) {
            continue;
        }
        if let Some(shape) = sizes_here.get(&name) {
            acc.sizes.push((name, shape.clone()));
        }
    }

    (sizes, sizes_here)
}

/// What building this class's components reads and adds to: the
/// lengths and numbers taken up so far, what the declarations settled,
/// and which `break` of a selective `extends` found something to drop.
///
/// One struct rather than eight arguments, because the loop carries
/// all eight along together and hands them all back.
pub(super) struct Built {
    /// How much of the model's list of measured arrays has been read.
    pub(super) taken: usize,
    /// The same for its list of settled numbers.
    pub(super) counted: usize,
    /// Record-valued declarations, kept until the array layer can say
    /// them: the name, the value, and whether it is already prefixed.
    pub(super) record_values: Vec<(String, Expr, bool)>,
    /// Array lengths by the class's own names.
    pub(super) sizes: HashMap<String, Vec<i64>>,
    /// The same by the instance path.
    pub(super) sizes_here: HashMap<String, Vec<i64>>,
    /// Parameter values in view.
    pub(super) local_consts: HashMap<String, f64>,
    /// Which `break` of a selective `extends` matched something.
    pub(super) broke_something: Vec<bool>,
}

/// Whether an `if` of an `initial equation` section whose condition
/// only the run can decide joins the initial equations rather than the
/// running ones. `OXIDELICA_NO_INITIAL_IF_JOINS` keeps the old reading
/// so that one binary can be measured both ways.
fn initial_if_joins_initial() -> bool {
    std::env::var_os("OXIDELICA_NO_INITIAL_IF_JOINS").is_none()
}

/// Whether an `if` holding no equations at all is allowed to stand
/// without an `else`. `OXIDELICA_NO_CHECK_ONLY_IF` is kept so that one
/// binary can be measured both ways.
fn keep_check_only_if() -> bool {
    std::env::var_os("OXIDELICA_NO_CHECK_ONLY_IF").is_none()
}

/// Whether a `for` in a branch only the run can choose is unrolled
/// into that branch rather than refused. `OXIDELICA_NO_LOOP_IN_BRANCH`
/// is kept so that one binary can be measured both ways.
fn unroll_loops_in_branches() -> bool {
    std::env::var_os("OXIDELICA_NO_LOOP_IN_BRANCH").is_none()
}

/// Unroll one `for` equation into the model, the way a branch the
/// compiler picked does it. Handed to [`push_conditional`] by the
/// caller that knows the class's names and shapes.
pub(super) type UnrollHere<'a> = &'a dyn Fn(&ForEquation, &mut Flat) -> Result<(), String>;

/// The equations a `for` in an undecided branch comes to, taken as
/// that branch's own.
///
/// How many equations a loop makes is settled before the run whenever
/// its range is: `for i in 1:size(r, 2)` is four rounds however the
/// condition above it falls, and four equations in a branch are what
/// the balance rule counts, written out or not. So the loop is
/// unrolled exactly as it would be in a branch the compiler picked,
/// and what it wrote is lifted out of the model and into the branch.
/// A range the compiler cannot count refuses inside the unrolling, as
/// it does anywhere else.
///
/// Only equations may come out. A `connect`, a check or a nested `if`
/// the run decides would each belong to the branch in a way this
/// lifting does not carry, so the loop is refused naming which.
fn unrolled_into_branch(
    loop_eq: &ForEquation,
    class_name: &str,
    unroll_here: UnrollHere<'_>,
    acc: &mut Flat,
) -> Result<Vec<EquationItem>, String> {
    let before = (
        acc.equations.len(),
        acc.connects.len(),
        acc.asserts.len(),
        acc.conditional.len(),
        acc.when_clauses.len(),
        acc.initial_equations.len(),
    );
    unroll_here(loop_eq, acc)?;
    let grew = [
        (acc.connects.len() > before.1, "a `connect`"),
        (acc.asserts.len() > before.2, "a check"),
        (acc.conditional.len() > before.3, "an `if` the run decides"),
        (acc.when_clauses.len() > before.4, "a `when`"),
        (
            acc.initial_equations.len() > before.5,
            "an initial equation",
        ),
    ];
    if let Some((_, what)) = grew.iter().find(|(grew, _)| *grew) {
        return Err(format!(
            "a `for` equation in `{class_name}` sits in an `if` branch whose condition is \
             not known at compile time, and its body holds {what}, which a branch the run \
             chooses cannot carry"
        ));
    }
    // The size ceiling keeps a cursor into the equations; one that had
    // already weighed what is lifted out must not point past the end.
    acc.counted_up_to = acc.counted_up_to.min(before.0);
    Ok(acc.equations.drain(before.0..).collect())
}

/// Record an `if` equation whose condition only the run can decide.
///
/// The spec calls such an `if` balanced: every branch, `else`
/// included, contributes the same number of equations, so the model
/// has one equation per position however the condition falls. What a
/// branch may not do is change the structure - no `connect`, since a
/// connection is drawn once and for all.
///
/// `tuple_here` is how an equation that fills several targets is read.
/// `unroll_here` is how a `for` in a branch is written out; where it
/// is `None` a loop in a branch is refused.
#[expect(clippy::too_many_arguments)]
pub(super) fn push_conditional<R, E>(
    if_equation: &IfEquation,
    class_name: &str,
    resolve_here: R,
    expand_here: E,
    tuple_here: equations::TupleHere<'_>,
    unroll_here: Option<UnrollHere<'_>>,
    no_loop_vars: &HashMap<String, f64>,
    acc: &mut Flat,
) -> Result<(), String>
where
    R: Fn(&Expr) -> Result<Expr, String>,
    E: Fn(&Expr, &HashMap<String, f64>) -> Result<Value, String>,
{
    let mut conditions = Vec::new();
    let mut branches: Vec<Vec<EquationItem>> = Vec::new();
    // The missing `else` is a complaint about counting, so it has
    // nothing to say where there is nothing to count: an `if` whose
    // branches hold only checks contributes no equation whichever way
    // the condition falls. The checks themselves are not dropped -
    // each leaves the guarded form `not guard or condition` below,
    // which is the same thing the balanced case already emits.
    let counts_nothing = keep_check_only_if()
        && if_equation
            .branches
            .iter()
            .all(|branch| branch.equations.is_empty() && branch.loops.is_empty());
    for (position, branch) in if_equation.branches.iter().enumerate() {
        let last = position + 1 == if_equation.branches.len();
        match (&branch.condition, last) {
            (Some(condition), false) => conditions.push(resolve_here(condition)?),
            (None, true) => {}
            (Some(condition), true) if counts_nothing => conditions.push(resolve_here(condition)?),
            (Some(_), true) => {
                return Err(format!(
                    "an `if` equation in `{class_name}` has a condition the compiler cannot \
                     decide and no `else`, so the model would have a different number of \
                     equations depending on it"
                ))
            }
            (None, false) => unreachable!("an else branch is always last"),
        }
        if !branch.connects.is_empty() {
            return Err(format!(
                "a `connect` in `{class_name}` sits in an `if` branch whose condition is not \
                 known at compile time; connections are structural"
            ));
        }
        let unroll_here = unroll_here.filter(|_| unroll_loops_in_branches());
        if !branch.loops.is_empty() && unroll_here.is_none() {
            return Err(format!(
                "a `for` equation in `{class_name}` sits in an `if` branch whose condition is \
                 not known at compile time; how many equations a loop makes is settled before \
                 the run"
            ));
        }
        if !branch.graph.is_empty() {
            return Err(format!(
                "a `Connections` clause in `{class_name}` sits in an `if` branch whose \
                 condition is not known at compile time; the connection graph is drawn once \
                 and for all"
            ));
        }
        if !branch.calls.is_empty() {
            return Err(format!(
                "a call standing on its own in `{class_name}` sits in an `if` branch whose \
                 condition is not known at compile time; what it is written for is what its \
                 body checks, and a check has nowhere to go from here"
            ));
        }
        if !branch.whens.is_empty() {
            return Err(format!(
                "a `when` in `{class_name}` sits in an `if` branch whose condition is not known \
                 at compile time; what happens at an event is part of the model rather than a \
                 value it works out"
            ));
        }
        let mut scalars = Vec::new();
        for equation in &branch.equations {
            let sides = match equations::targets_below(equation) {
                Some(targets) => tuple_here(targets, &equation.rhs)?,
                None => vec![(
                    expand_here(&equation.lhs, no_loop_vars)?,
                    expand_here(&equation.rhs, no_loop_vars)?,
                )],
            };
            let (mut left, mut right) = (Vec::new(), Vec::new());
            for (lhs, rhs) in sides {
                lhs.flatten_into(&mut left);
                rhs.flatten_into(&mut right);
            }
            if left.len() != right.len() {
                return Err(format!(
                    "an equation in `{class_name}` puts {} value(s) against {}",
                    left.len(),
                    right.len()
                ));
            }
            for (lhs, rhs) in left.into_iter().zip(right) {
                scalars.push(EquationItem {
                    lhs,
                    rhs,
                    origin: acc.origin.clone(),
                });
            }
        }
        if let Some(unroll_here) = unroll_here {
            for loop_eq in &branch.loops {
                scalars.extend(unrolled_into_branch(loop_eq, class_name, unroll_here, acc)?);
            }
        }
        branches.push(scalars);
    }
    let wanted = branches[0].len();
    if let Some(odd) = branches.iter().position(|branch| branch.len() != wanted) {
        return Err(format!(
            "the branches of an `if` equation in `{class_name}` are not balanced: \
             {wanted} equation(s) in the first, {} in branch {}",
            branches[odd].len(),
            odd + 1
        ));
    }
    // A check written in a branch holds only while that branch is the
    // one taken, and which one that is the run decides. So each check
    // becomes one that always holds and says nothing where the branch
    // is not taken: `not guard or condition`. The guard is the branch's
    // own condition together with the denial of every condition before
    // it, which is what testing a chain in order comes to.
    for (position, branch) in if_equation.branches.iter().enumerate() {
        if branch.asserts.is_empty() {
            continue;
        }
        let mut guard: Option<Expr> = None;
        for earlier in conditions.iter().take(position) {
            let denied = Expr::Not(std::sync::Arc::new(earlier.clone()));
            guard = Some(match guard {
                None => denied,
                Some(built) => Expr::And(std::sync::Arc::new(built), std::sync::Arc::new(denied)),
            });
        }
        if let Some(own) = conditions.get(position) {
            guard = Some(match guard {
                None => own.clone(),
                Some(built) => {
                    Expr::And(std::sync::Arc::new(built), std::sync::Arc::new(own.clone()))
                }
            });
        }
        for (condition, message) in &branch.asserts {
            let condition = resolve_here(condition)?;
            let held = match &guard {
                None => condition,
                Some(guard) => Expr::Or(
                    std::sync::Arc::new(Expr::Not(std::sync::Arc::new(guard.clone()))),
                    std::sync::Arc::new(condition),
                ),
            };
            acc.asserts.push((held, message.clone()));
        }
    }
    // An `if` that contributes no equation has nothing for the
    // compiler to settle a mode about; the guarded checks above are
    // the whole of what it left behind.
    if counts_nothing {
        return Ok(());
    }
    // An `if` written in an `initial equation` section says where the
    // run begins, whichever way its condition falls, and a branch the
    // run chooses is a mode of the running model: carried there, its
    // equations were counted against the running unknowns, and the
    // soft starter's `if start then mode = Up else mode = Off` left the
    // model one equation over. Each position is one initial equation,
    // its two sides chosen by the same chain of conditions - and a side
    // every branch writes alike stands as written, so that `mode` is
    // still the name an initial equation pins rather than a choice
    // between `mode` and `mode`.
    if if_equation.initial && initial_if_joins_initial() {
        let last = branches.len() - 1;
        for position in 0..wanted {
            let side = |pick: fn(&EquationItem) -> &Expr| {
                let mut value = pick(&branches[last][position]).clone();
                if branches
                    .iter()
                    .all(|branch| *pick(&branch[position]) == value)
                {
                    return value;
                }
                for index in (0..last).rev() {
                    value = Expr::If(
                        std::sync::Arc::new(conditions[index].clone()),
                        std::sync::Arc::new(pick(&branches[index][position]).clone()),
                        std::sync::Arc::new(value),
                    );
                }
                value
            };
            acc.initial_equations.push(EquationItem {
                lhs: side(|equation| &equation.lhs),
                rhs: side(|equation| &equation.rhs),
                origin: branches[0][position].origin.clone(),
            });
        }
        return Ok(());
    }
    acc.conditional.push(ConditionalEquations {
        conditions,
        branches,
    });
    Ok(())
}

/// Whether a number handed to a class as the name of its holder's
/// parameter is offered to the lengths measured beside its `extends`.
/// `OXIDELICA_NO_HANDED_NAMES` closes the road, so that one binary
/// gives both numbers.
fn handed_names_open() -> bool {
    std::env::var_os("OXIDELICA_NO_HANDED_NAMES").is_none()
}

/// Whether what an `extends` redeclares is read before what came down
/// from the site, as it was before. `OXIDELICA_EXTENDS_REDECLARE_FIRST`
/// keeps the old order, so that one binary gives both numbers.
fn extends_redeclare_first() -> bool {
    std::env::var_os("OXIDELICA_EXTENDS_REDECLARE_FIRST").is_some()
}

/// Whether a `redeclare model extends` is left out of what its
/// enclosing class hands its bases, as it was before: the switch that
/// lets one binary give both numbers.
fn class_extension_off() -> bool {
    std::env::var_os("OXIDELICA_NO_CLASS_EXTENSION").is_some()
}

/// The `constrainedby` of a redeclaration written in a class body.
fn written_constraint(
    class: Option<&String>,
    gives: Option<&crate::ast::Constraint>,
) -> Option<Box<crate::ast::Constrained>> {
    let class = class.filter(|_| !super::redeclared_constraints_unheard())?;
    let (modifiers, inside) = gives.cloned().unwrap_or_default();
    Some(Box::new(crate::ast::Constrained {
        class: class.clone(),
        modifiers,
        each_modifiers: Vec::new(),
        inside,
    }))
}
