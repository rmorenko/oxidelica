//! Connections: the sets they make, the buses they fill, what a
//! stream carries, and the graph they must not close.

use super::*;

/// Resolve both sides of a `connect` into instance paths and pair them.
///
/// A subscripted reference folds to one path; a whole array of
/// connectors pairs element by element with the other side, which must
/// then have the same length. Connections to components a condition
/// left out are dropped, like everywhere else.
#[expect(clippy::too_many_arguments)]
pub(super) fn push_connects(
    a: &Expr,
    b: &Expr,
    shapes: &Shapes,
    prefix: &str,
    outers: &HashMap<String, String>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    acc: &mut Flat,
) -> Result<(), String> {
    let side = |expr: &Expr| -> Result<Vec<String>, String> {
        let value = expand(
            &prefix_expr(expr, prefix, outers),
            shapes,
            registry,
            scope,
            imports,
            0,
        )?;
        let mut items = Vec::new();
        value.flatten_into(&mut items);
        items
            .into_iter()
            .map(|item| match item {
                Expr::Ref(path) => Ok(path),
                other => Err(format!(
                    "a side of connect must reference connectors, found {other:?}"
                )),
            })
            .collect()
    };
    let (left, right) = (side(a)?, side(b)?);
    // A `connect` to a component that was switched off is nothing at
    // all: the machines of the library write `connect(ir,
    // damperCage.i)` beside a `damperCage ... if useDamperCage`, and
    // with the cage off the right side is one bare name of no shape
    // while the left is a run of two. Counted against each other,
    // that is a refusal about a connection nobody asked for.
    let gone = |held: &[String]| held.iter().any(|name| acc.is_disabled(name));
    // A side switched off may also expand to no names at all: an array
    // of connectors `C_in[Medium.nC] if use_C_in` that was left out is
    // measured by nobody, and it came back as nothing - so there was no
    // name for the test above to ask about, and every source of a
    // medium with trace substances was refused for connecting nothing
    // to one input. The name the side was written with is asked too.
    let written_gone = |expr: &Expr| {
        disabled_connects_open()
            && matches!(prefix_expr(expr, prefix, outers), Expr::Ref(name) if acc.is_disabled(&name))
    };
    if gone(&left) || gone(&right) || written_gone(a) || written_gone(b) {
        return Ok(());
    }
    if left.len() != right.len() {
        return Err(format!(
            "connect between {} and {} connector(s): connect({}, {})",
            left.len(),
            right.len(),
            crate::flatten::names::sketch(a),
            crate::flatten::names::sketch(b),
        ));
    }
    // A connector named here is "outside" when it is a port of the very
    // class the `connect` is written in, rather than of one of its
    // components: `connect(inner.c, c)` in Sub makes `c` outside and
    // `inner.c` inside, and the names differ by exactly that - an
    // outside port sits directly under the class prefix.
    //
    // The top-level model is nobody's component, so nothing there is
    // outside; an empty prefix would otherwise call every connector
    // outside and flip the sign of the whole node.
    // A member of an outside port is outside too: `connect(a.pin[1],
    // b.pin[1])` written in a class whose ports are `a` and `b` joins
    // two ports of that class, one phase of each, and both ends stand
    // where their ports stand. What decides the side is the head of
    // the path - the component the port belongs to - and a member
    // named below it does not move it inside.
    let is_outside = |path: &str| {
        !prefix.is_empty()
            && path.strip_prefix(prefix).is_some_and(|rest| {
                // The head of what is left is the component the port
                // belongs to, and it is the class's own port when
                // nothing stands above it. What is named below - one
                // phase of a plug - belongs to that same port and
                // stands where it stands.
                let head = rest.split('.').next().unwrap_or(rest);
                acc.connectors.contains_key(&format!("{prefix}{head}"))
            })
    };
    for (a, b) in left.into_iter().zip(right) {
        if acc.is_disabled(&a) || acc.is_disabled(&b) {
            continue;
        }
        for side in [&a, &b] {
            if is_outside(side) && !acc.outside.contains(side) {
                acc.outside.push(side.clone());
            }
        }
        // Which side of the class boundary each end stands on, kept
        // with the end rather than in a list beside it. A port on the
        // boundary is outside in the `connect` its own class writes
        // and inside in the one its parent writes, and a list of
        // paths cannot hold both readings of the same path.
        let (side_a, side_b) = (is_outside(&a), is_outside(&b));
        acc.connects.push((a, side_a, b, side_b));
    }
    Ok(())
}

/// Give every expandable connector the members its connections name.
///
/// A bus declares nothing of its own: `connect(bus.speed, sensor.w)`
/// is what creates `bus.speed`, and it takes the type of the other
/// side. Buses connected to each other share one pool of members, so a
/// sub-bus carries everything its parent does and the matching members
/// are connected in turn.
pub(super) fn expand_buses(
    registry: &HashMap<&str, &ClassDef>,
    acc: &mut Flat,
) -> Result<(), String> {
    let mut buses: Vec<String> = acc
        .connectors
        .iter()
        .filter(|(_, class_name)| registry[class_name.as_str()].expandable)
        .map(|(path, _)| path.clone())
        .collect();
    if buses.is_empty() {
        return Ok(());
    }
    buses.sort();
    let index: HashMap<&str, usize> = buses.iter().map(|p| p.as_str()).zip(0..).collect();

    // Buses joined directly share their members.
    let mut parent: Vec<usize> = (0..buses.len()).collect();
    fn root(parent: &mut Vec<usize>, i: usize) -> usize {
        if parent[i] != i {
            let found = root(parent, parent[i]);
            parent[i] = found;
        }
        parent[i]
    }
    for (a, _, b, _) in &acc.connects {
        if let (Some(&ia), Some(&ib)) = (index.get(a.as_str()), index.get(b.as_str())) {
            let (ra, rb) = (root(&mut parent, ia), root(&mut parent, ib));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    // The connections that join one bus to another, with the side each
    // end stands on: what a member of the pool is joined along.
    let mut direct: Vec<(String, bool, String, bool)> = acc
        .connects
        .iter()
        .filter(|(a, _, b, _)| index.contains_key(a.as_str()) && index.contains_key(b.as_str()))
        .cloned()
        .collect();
    // Two buses joined join the buses they hold, name for name: a
    // stack's bus holds a bus per cell, and `connect(stack.stackBus,
    // transcription.stackBus)` says that the cell buses on either side
    // are one - which a pool keyed by the outer buses alone never
    // heard, so what the cells put on their buses never reached the
    // block that reads them.
    if bus_sides_open() {
        let mut at = 0;
        while at < direct.len() {
            let (a, side_a, b, side_b) = direct[at].clone();
            for held in &buses {
                let Some(rest) = held.strip_prefix(&format!("{a}.")) else {
                    continue;
                };
                let other = format!("{b}.{rest}");
                if !index.contains_key(other.as_str()) {
                    continue;
                }
                let known = direct
                    .iter()
                    .any(|(x, _, y, _)| (x == held && y == &other) || (x == &other && y == held));
                if !known {
                    direct.push((held.clone(), side_a, other, side_b));
                }
            }
            at += 1;
        }
        for (a, _, b, _) in &direct {
            let (ra, rb) = (
                root(&mut parent, index[a.as_str()]),
                root(&mut parent, index[b.as_str()]),
            );
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let mut groups: HashMap<usize, Vec<String>> = HashMap::new();
    for (i, bus) in buses.iter().enumerate() {
        let group = root(&mut parent, i);
        groups.entry(group).or_default().push(bus.clone());
    }

    // Every `<bus>.<member>` a connection names, with the other side
    // of that connection: the only place its type can come from.
    let mut pending: Vec<(usize, String, String)> = Vec::new();
    for (a, _, b, _) in &acc.connects {
        for (side, other) in [(a, b), (b, a)] {
            if acc.connectors.contains_key(side) {
                continue;
            }
            let Some((head, member)) = side.rsplit_once('.') else {
                continue;
            };
            let Some(&position) = index.get(head) else {
                continue;
            };
            pending.push((
                root(&mut parent, position),
                member.to_string(),
                other.clone(),
            ));
        }
    }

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
    let mut fresh: Vec<(String, bool, String, bool)> = Vec::new();
    loop {
        let mut progress = false;
        let mut waiting = Vec::new();
        for (group, member, other) in pending {
            let paths: Vec<String> = groups[&group]
                .iter()
                .map(|bus| format!("{bus}.{member}"))
                .collect();
            // Another connection may have created it already.
            if acc.connectors.contains_key(&paths[0]) {
                continue;
            }
            // The type comes from the other side, which must itself be
            // a connector by now - it may be a bus member created in an
            // earlier round.
            let Some(class_name) = acc.connectors.get(&other).cloned() else {
                waiting.push((group, member, other));
                continue;
            };
            let class = registry[class_name.as_str()];
            for path in &paths {
                instantiate(registry, class, &format!("{path}."), &env, acc, 0)?;
                acc.connectors.insert(path.clone(), class_name.clone());
            }
            // Matching members of joined buses are connected - along
            // the connections that joined the buses, each end on the
            // side of the class boundary its bus was joined from. A
            // star from the first bus with both ends called inside put
            // a bus that is a port of the class writing the `connect`
            // in its set twice, once from each side, and the set stated
            // the same equality twice: every battery stack's cell bus
            // was one equation over for each signal it carries.
            match bus_sides_open() {
                true => {
                    for (a, side_a, b, side_b) in &direct {
                        if root(&mut parent, index[a.as_str()]) == group {
                            fresh.push((
                                format!("{a}.{member}"),
                                *side_a,
                                format!("{b}.{member}"),
                                *side_b,
                            ));
                        }
                    }
                }
                false => {
                    for path in &paths[1..] {
                        fresh.push((paths[0].clone(), false, path.clone(), false));
                    }
                }
            }
            progress = true;
        }
        pending = waiting;
        if pending.is_empty() || !progress {
            break;
        }
    }
    if let Some((_, member, other)) = pending.first() {
        return Err(format!(
            "connect({other}, ...{member}): a bus member takes its type from the other \
             side of the connection, and `{other}` is not a connector"
        ));
    }
    acc.connects.append(&mut fresh);
    // A bus may declare members of its own as well as taking the ones
    // its connections name - the standard library's control bus writes
    // out the five signals it expects - and a declared member nothing
    // connects to has no equation at all. 9.1.3 says what it is worth:
    // a potential variable with no connections is zero, the same as
    // any unconnected connector variable. Left without one it was an
    // unknown more than the model had equations, which is what two
    // hundred and twenty-three models were refused for.
    //
    // The zero is owed once per pool, not once per bus: the buses of a
    // group are joined, so the copies of a declared member are already
    // equal to one another, and a zero on each of them stated the same
    // value again. A nested bus that leaves one of its declared signals
    // undriven was one equation over for every bus in its group beyond
    // the first - `OneAxis` carries the robot's control bus with five
    // axes it never wires. `OXIDELICA_NO_BUS_ZERO_POOL` zeroes every
    // bus again, so one binary gives both numbers.
    let pooled = std::env::var_os("OXIDELICA_NO_BUS_ZERO_POOL").is_none();
    let mut zeroed: HashSet<(usize, String)> = HashSet::new();
    for (position, bus) in buses.iter().enumerate() {
        let group = root(&mut parent, position);
        let Some(class_name) = acc.connectors.get(bus) else {
            continue;
        };
        let class = registry[class_name.as_str()];
        for member in &class.components {
            let path = format!("{bus}.{}", member.name);
            // Only what a connection could have carried. A bus may
            // state how big it is - a battery stack's bus declares
            // `parameter Integer Ns` and its cells hang off that - and
            // a parameter is not a potential variable the connection
            // semantics say anything about: it has a value already.
            // Given a zero here it lost the one the model wrote, and
            // the stack was refused for a count below the minimum its
            // own declaration states.
            if matches!(
                member.variability,
                Variability::Parameter | Variability::Constant
            ) {
                continue;
            }
            let stated = acc
                .equations
                .iter()
                .any(|equation| names_it(&equation.lhs, &path) || names_it(&equation.rhs, &path));
            if stated || acc.connectors.contains_key(&path) {
                continue;
            }
            if !acc.components.iter().any(|c| c.name == path) {
                continue;
            }
            // Only copies the joining ties together share a zero. Two
            // buses are joined whole, every declared member with them,
            // only while neither holds a connector of its own; once a
            // connection has hung one on a bus, the join is cut into
            // those connectors and an undriven copy stands alone and
            // keeps a zero of its own: `PathPlanning1` lost seven
            // equations when it was pooled.
            let prefix = format!("{bus}.");
            let tied = !acc.connectors.keys().any(|key| key.starts_with(&prefix));
            if pooled && tied && !zeroed.insert((group, member.name.clone())) {
                continue;
            }
            // What "zero" is depends on the type: a Boolean signal
            // stands at false, and equating it to a number is a type
            // error rather than a value.
            let rhs = match member.type_name.as_str() {
                "Boolean" => Expr::Bool(false),
                _ => Expr::Number(0.0),
            };
            acc.equations.push(EquationItem {
                lhs: Expr::Ref(path),
                rhs,
                origin: acc.origin.clone(),
            });
        }
    }
    Ok(())
}

/// Whether the members of joined buses are joined along the bus
/// connections with their sides. `OXIDELICA_NO_BUS_SIDES` joins them in
/// a star from the first bus, all inside, as before, so that one binary
/// gives both numbers.
fn bus_sides_open() -> bool {
    std::env::var_os("OXIDELICA_NO_BUS_SIDES").is_none()
}

/// Whether an expression names exactly this variable.
fn names_it(expr: &Expr, path: &str) -> bool {
    matches!(expr, Expr::Ref(name) if name == path)
}

/// What a connector class holds, base classes included and record
/// members spread into their fields.
///
/// A connector may say what it holds through an `extends`: the fluid
/// ports of the library are one `FluidPort` carrying the flow, the
/// pressure and the streams, and `FluidPort_a` and `FluidPort_b` add
/// nothing to it but an icon. Read from the class alone those two
/// hold nothing at all - which is how eight valve models reached the
/// run with `inStream` still standing in their equations.
pub(super) fn connector_members(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Vec<Component> {
    fn gather(
        registry: &HashMap<&str, &ClassDef>,
        class: &ClassDef,
        out: &mut Vec<Component>,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for extend in &class.extends {
            if let Some(base) = lookup(registry, &extend.base, &class.name, &class.imports) {
                gather(registry, base, out, depth + 1);
            }
        }
        for component in &class.components {
            // A member that is a record is not one variable but the
            // fields it holds: the magnetic ports of the
            // fundamental-wave machines carry a complex potential and
            // a complex flux, and flattening knows those by `V_m.re`
            // and `V_m.im`. Equating the record's own name would name
            // a variable the flat model does not have. A field with
            // dimensions of its own is left whole, since the name it
            // would take is not one this knows.
            let held = lookup(registry, &component.type_name, &class.name, &class.imports)
                .filter(|of| of.kind == ClassKind::Record)
                .filter(|_| component.dimensions.is_empty());
            match held {
                Some(record) => {
                    let mut fields = Vec::new();
                    gather(registry, record, &mut fields, depth + 1);
                    for mut field in fields {
                        field.name = format!("{}.{}", component.name, field.name);
                        field.flow = component.flow;
                        field.stream = component.stream;
                        field.variability = component.variability;
                        out.push(field);
                    }
                }
                None => out.push(component.clone()),
            }
        }
    }
    let mut out = Vec::new();
    gather(registry, class, &mut out, 0);
    out
}

/// Replace `inStream(...)` and `actualStream(...)` with the mix the
/// connection set defines for them.
pub(super) fn resolve_streams(expr: &Expr, context: &StreamContext) -> Result<Expr, String> {
    Ok(match expr {
        Expr::Call(name, args) if name == "inStream" || name == "actualStream" => {
            let [Expr::Ref(target)] = args.as_slice() else {
                return Err(format!(
                    "`{name}` expects a single reference to a stream variable"
                ));
            };
            stream_mix(target, context, name == "actualStream")?
        }
        // And the same, further down. Written out by hand this walk
        // stopped at the variants it had not named - a subscript
        // among them, which is where eight valve models kept their
        // `inStream`: the enthalpy reaches the medium as
        // `waterBaseProp_ph(p, inStream(h), 0, 0)[9]`, and the walk
        // never looked inside the index.
        other => other.try_map_children(&mut |e| resolve_streams(e, context))?,
    })
}

/// The value flowing towards a port: what the other ports of its node
/// push out, weighted by how hard they push. `actual` wraps it into
/// `actualStream`: the incoming mix when the flow enters, the port's
/// own outflow when it leaves.
pub(super) fn stream_mix(
    name: &str,
    context: &StreamContext,
    actual: bool,
) -> Result<Expr, String> {
    let Some((path, member)) = name.rsplit_once('.') else {
        return Err(format!(
            "`inStream` expects a connector's stream variable, got `{name}`"
        ));
    };
    let Some(class_name) = context.connectors.get(path) else {
        return Err(format!(
            "`{path}` is not a connector, so `inStream({name})` has no meaning"
        ));
    };
    let class = context.registry[class_name.as_str()];
    let held = connector_members(context.registry, class);
    // A stream member that is an array reaches here one element at a
    // time: `inStream(port.C_outflow)` over `C_outflow[nC]` was spread
    // into `port.C_outflow[1]` and so on before the streams were
    // resolved. The declaration is the member without its subscript,
    // and the element keeps it: what the other ports push is the same
    // element of theirs.
    let declared = match element_streams_open() {
        true => member.split_once('[').map_or(member, |(bare, _)| bare),
        false => member,
    };
    let Some(component) = held.iter().find(|c| c.name == declared) else {
        return Err(format!("connector `{class_name}` has no member `{member}`"));
    };
    if !component.stream {
        return Err(format!(
            "`{name}` is not a stream variable; `inStream` reads only those"
        ));
    }
    let flow_name = held
        .iter()
        .find(|c| c.flow)
        .map(|c| c.name.clone())
        .expect("checked when the connection sets were built");
    // The walk up reads every side from the set itself, so the switch
    // that asks for the sides as they were read before leads to the
    // older road below.
    if stream_through_port_open() && stream_side_by_set_open() {
        let heard = heard_by(path, member, &flow_name, context.parent_set, true);
        return Ok(match actual {
            true => the_actual_stream(name, path, &flow_name, heard),
            false => heard,
        });
    }
    let others: Vec<&String> = context.nodes[path]
        .iter()
        .filter(|other| other.as_str() != path)
        .collect();
    let in_stream = match others.as_slice() {
        // An unconnected port hears its own outflow back.
        [] => Expr::Ref(name.to_string()),
        // Two on a node: each hears exactly the other.
        [other] => Expr::Ref(format!("{other}.{member}")),
        // A junction: the mix of what the others push into the node,
        // weighted by their outbound flows, floored so the division
        // survives every flow going quiet.
        _ => {
            // The specification weighs each port by `positiveMax(-m,
            // eps)` on both halves of the fraction, and the floor is
            // not decoration: weighted by `max(-m, 0)` on top, a node
            // whose flows have all gone quiet mixes to exactly zero -
            // not to any port's value but to the number a division of
            // nothing by the floor leaves behind. Zero enthalpy is
            // outside the steam tables, so the model that starts at
            // rest dies before its first Newton step with a value no
            // port ever held. With the floor on both halves the quiet
            // node mixes to the plain average of what its neighbours
            // hold, and a port that pushes something still drowns the
            // floor by ten orders of magnitude.
            // Which way a port's flow points into the node depends on
            // which side of its class it is: an inside connector pushes
            // when its flow is negative, an outside one - a port of the
            // class the connection was written in - when it is
            // positive. That is the sign convention of 9.1.2, and it is
            // the whole of the inside/outside distinction here.
            //
            // And the side is the one `other` stands on in the set it
            // shares with the reader, not whether it is outside in some
            // set: a wrapper's port is outside in its own class and
            // inside in its parent's, and the sinks of the parent hear
            // it as an inside connector pushing out.
            let inflow = |other: &str| {
                let flow = Expr::Ref(format!("{other}.{flow_name}"));
                let shared = match stream_side_by_set_open() {
                    true => context.side_in.get(&(path.to_string(), other.to_string())),
                    false => None,
                };
                let outside = match shared {
                    Some(side) => *side,
                    None => context.outside.iter().any(|known| known == other),
                };
                if outside {
                    flow
                } else {
                    Expr::Neg(std::sync::Arc::new(flow))
                }
            };
            let weight = |other: &str| {
                Expr::Call(
                    "max".to_string(),
                    vec![inflow(other), Expr::Number(STREAM_EPS)],
                )
            };
            let sum = |terms: Vec<Expr>| {
                terms
                    .into_iter()
                    .reduce(|a, b| {
                        Expr::Bin(BinOp::Add, std::sync::Arc::new(a), std::sync::Arc::new(b))
                    })
                    .expect("at least two others")
            };
            let numerator = sum(others
                .iter()
                .map(|other| {
                    Expr::Bin(
                        BinOp::Mul,
                        std::sync::Arc::new(weight(other)),
                        std::sync::Arc::new(Expr::Ref(format!("{other}.{member}"))),
                    )
                })
                .collect());
            let denominator = sum(others.iter().map(|other| weight(other)).collect());
            Expr::Bin(
                BinOp::Div,
                std::sync::Arc::new(numerator),
                std::sync::Arc::new(denominator),
            )
        }
    };
    Ok(match actual {
        true => the_actual_stream(name, path, &flow_name, in_stream),
        false => in_stream,
    })
}

/// `actualStream`: what a port hears while its flow enters, its own
/// outflow while it leaves.
fn the_actual_stream(name: &str, path: &str, flow_name: &str, heard: Expr) -> Expr {
    Expr::If(
        std::sync::Arc::new(Expr::Rel(
            crate::ast::RelOp::Gt,
            std::sync::Arc::new(Expr::Ref(format!("{path}.{flow_name}"))),
            std::sync::Arc::new(Expr::Number(0.0)),
        )),
        std::sync::Arc::new(heard),
        std::sync::Arc::new(Expr::Ref(name.to_string())),
    )
}

/// The nodes and edges of the connection graph the clauses draw.
///
/// A node is anything a `root`, `potentialRoot` or `branch` names, plus
/// every connector a `connect` brings in one member at a time. An edge
/// is a written branch or a connection between two nodes already there.
/// This is the shape both root selection and depth measurement work
/// over, so it is built once and shared.
fn graph_nodes_and_edges(
    clauses: &[GraphClause],
    connects: &[(String, bool, String, bool)],
) -> (Vec<String>, Vec<(String, String)>) {
    let mut nodes: Vec<String> = Vec::new();
    let remember = |name: &str, nodes: &mut Vec<String>| {
        if !nodes.iter().any(|known| known == name) {
            nodes.push(name.to_string());
        }
    };
    for clause in clauses {
        match clause {
            GraphClause::Root(node) | GraphClause::PotentialRoot(node, _) => {
                remember(node, &mut nodes)
            }
            GraphClause::Branch(a, b) => {
                remember(a, &mut nodes);
                remember(b, &mut nodes);
            }
        }
    }
    // A `connect` between two nodes of the graph is a branch of it as
    // surely as one written out.
    let mut edges: Vec<(String, String)> = clauses
        .iter()
        .filter_map(|clause| match clause {
            GraphClause::Branch(a, b) => Some((a.clone(), b.clone())),
            _ => None,
        })
        .collect();
    // Two multibody frames are connected as frames, and it is the
    // orientation inside each that the graph is drawn over: a
    // `connect` between two connectors holding one is a branch between
    // the two of them. The member is read off the nodes the clauses
    // named - `frame_a.R` says the member is `R` - and a connection
    // brings its other side into the graph only where one side is
    // already there, so a connection between signals never invents a
    // node of its own. That spreads a step at a time, so it goes round
    // until nothing more joins.
    let members: Vec<String> = nodes
        .iter()
        .filter_map(|node| node.rsplit_once('.').map(|(_, member)| member.to_string()))
        .fold(Vec::new(), |mut seen, member| {
            if !seen.contains(&member) {
                seen.push(member);
            }
            seen
        });
    loop {
        let mut joined = false;
        for (a, _, b, _) in connects {
            for member in &members {
                let (left, right) = (format!("{a}.{member}"), format!("{b}.{member}"));
                match (nodes.contains(&left), nodes.contains(&right)) {
                    (true, false) => {
                        nodes.push(right);
                        joined = true;
                    }
                    (false, true) => {
                        nodes.push(left);
                        joined = true;
                    }
                    _ => {}
                }
            }
        }
        if !joined {
            break;
        }
    }
    for (a, _, b, _) in connects {
        if nodes.contains(a) && nodes.contains(b) {
            edges.push((a.clone(), b.clone()));
            continue;
        }
        for member in &members {
            let (left, right) = (format!("{a}.{member}"), format!("{b}.{member}"));
            if nodes.contains(&left) && nodes.contains(&right) {
                edges.push((left, right));
            }
        }
    }
    (nodes, edges)
}

/// How deep each node sits below the root of its part, measured by a
/// breadth-first walk from the chosen roots along the same edges.
///
/// `Connections.rooted(a)` asks whether `a` is the end of a branch
/// nearer the root than its other end, which is a question about depth
/// rather than about being a root. A node the walk never reaches keeps
/// no depth, and asking `rooted` of it is refused rather than guessed.
/// Which part of the overconstrained graph each node sits in once the
/// written branches, and only those, have been drawn.
///
/// Section 9.4 makes a `connect` of two connectors holding an
/// overconstrained record an edge of a graph rather than an equality,
/// and what the edge comes to is decided by a spanning tree. A written
/// `branch` is an edge of the tree by force - and one the component
/// writes the equation for itself: `PlugToPin_p` says
/// `plug_p.reference.gamma = pin_p.reference.gamma` in its own
/// equation section. So two nodes a branch already ties together are
/// spoken for before a single connection is looked at, and a
/// connection joining two nodes of one such part closes a loop: it
/// owes the record's `equalityConstraint` rather than an equality,
/// and for the quasi-static reference angle that constraint is a
/// residue of no elements at all - no equation.
///
/// What comes back is a part number per node. The connection sets are
/// where the rest of the tree is drawn, so that is where the numbers
/// are used: a set joins its members in order and writes an equality
/// only where the two sides are in different parts.
pub(super) fn branch_parts(clauses: &[GraphClause]) -> HashMap<String, usize> {
    let mut nodes: Vec<&str> = Vec::new();
    for clause in clauses {
        if let GraphClause::Branch(a, b) = clause {
            for end in [a, b] {
                if !nodes.contains(&end.as_str()) {
                    nodes.push(end);
                }
            }
        }
    }
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    fn root_of(parent: &mut Vec<usize>, index: usize) -> usize {
        if parent[index] != index {
            let found = root_of(parent, parent[index]);
            parent[index] = found;
        }
        parent[index]
    }
    let at = |name: &str, nodes: &[&str]| {
        nodes
            .iter()
            .position(|known| *known == name)
            .expect("a branch's ends are nodes")
    };
    for clause in clauses {
        if let GraphClause::Branch(a, b) = clause {
            let (ia, ib) = (at(a, &nodes), at(b, &nodes));
            let (ra, rb) = (root_of(&mut parent, ia), root_of(&mut parent, ib));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    (0..nodes.len())
        .map(|index| {
            let part = root_of(&mut parent, index);
            (nodes[index].to_string(), part)
        })
        .collect()
}

/// How deep each node sits below the root of its part, measured by a
/// breadth-first walk from the chosen roots along the same edges.
///
/// `Connections.rooted(a)` asks whether `a` is the end of a branch
/// nearer the root than its other end, which is a question about depth
/// rather than about being a root. A node the walk never reaches keeps
/// no depth, and asking `rooted` of it is refused rather than guessed.
fn graph_depths(
    clauses: &[GraphClause],
    connects: &[(String, bool, String, bool)],
    roots: &HashMap<String, bool>,
) -> HashMap<String, i64> {
    let (_nodes, edges) = graph_nodes_and_edges(clauses, connects);
    let mut neighbours: HashMap<&str, Vec<&str>> = HashMap::new();
    for (a, b) in &edges {
        neighbours.entry(a).or_default().push(b);
        neighbours.entry(b).or_default().push(a);
    }
    let mut depth: HashMap<String, i64> = HashMap::new();
    // From every chosen root at once, so a node's depth is its
    // distance to the nearest root - the same order the roots were
    // chosen in, so ties break the same way each time.
    let mut frontier: Vec<&str> = roots
        .iter()
        .filter(|(_, is_root)| **is_root)
        .map(|(node, _)| node.as_str())
        .collect();
    frontier.sort_unstable();
    for node in &frontier {
        depth.insert((*node).to_string(), 0);
    }
    let mut level = 0;
    while !frontier.is_empty() {
        level += 1;
        let mut next: Vec<&str> = Vec::new();
        for node in frontier {
            for &neighbour in neighbours.get(node).into_iter().flatten() {
                if !depth.contains_key(neighbour) {
                    depth.insert(neighbour.to_string(), level);
                    next.push(neighbour);
                }
            }
        }
        next.sort_unstable();
        frontier = next;
    }
    depth
}

/// Break an overconstrained connection graph open, and say which nodes
/// ended up as roots.
///
/// Every part of the graph needs exactly one root: with none there is
/// nothing for the rest of it to be measured against, and with two the
/// equations that hold a loop closed would be stated twice. A declared
/// root is taken as given; a potential one serves where a part has
/// none, lowest priority first and by name after that, so the same
/// model always breaks the same way.
pub(super) fn choose_roots(
    clauses: &[GraphClause],
    connects: &[(String, bool, String, bool)],
) -> Result<HashMap<String, bool>, String> {
    if clauses.is_empty() {
        return Ok(HashMap::new());
    }
    let (nodes, edges) = graph_nodes_and_edges(clauses, connects);

    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    fn root_of(parent: &mut Vec<usize>, index: usize) -> usize {
        if parent[index] != index {
            let found = root_of(parent, parent[index]);
            parent[index] = found;
        }
        parent[index]
    }
    // Every edge names nodes of the graph: a branch puts its ends
    // there, and a connection counts only when both ends are already in.
    let at = |name: &String| {
        nodes
            .iter()
            .position(|known| known == name)
            .expect("edges name nodes of the graph")
    };
    // The written branches first: they cannot be broken, so two roots
    // they tie together are two roots of one tree, and that is refused
    // below. A connection is a breakable edge (9.4), and one joining
    // two trees that each hold a declared root is the edge the forest
    // breaks - the least breaking that leaves every tree one root. The
    // connection sets break the same edges when they write equalities.
    let written = clauses
        .iter()
        .filter(|clause| matches!(clause, GraphClause::Branch(..)))
        .count();
    let declares = |index: usize| {
        clauses
            .iter()
            .any(|clause| matches!(clause, GraphClause::Root(node) if node == &nodes[index]))
    };
    let mut rooted: Vec<bool> = (0..nodes.len()).map(declares).collect();
    for (number, (a, b)) in edges.iter().enumerate() {
        let (ra, rb) = (root_of(&mut parent, at(a)), root_of(&mut parent, at(b)));
        if ra == rb {
            continue;
        }
        if number >= written
            && rooted[ra]
            && rooted[rb]
            && std::env::var_os("OXIDELICA_JOIN_ROOTS").is_none()
        {
            continue;
        }
        parent[ra] = rb;
        rooted[rb] = rooted[rb] || rooted[ra];
    }

    let mut chosen: HashMap<String, bool> =
        nodes.iter().map(|node| (node.clone(), false)).collect();
    let mut parts: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..nodes.len() {
        let part = root_of(&mut parent, index);
        parts.entry(part).or_default().push(index);
    }
    let mut ordered: Vec<&Vec<usize>> = parts.values().collect();
    ordered.sort_by_key(|part| nodes[part[0]].clone());
    for part in ordered {
        let declared: Vec<&str> = part
            .iter()
            .filter(|index| {
                clauses.iter().any(
                    |clause| matches!(clause, GraphClause::Root(node) if node == &nodes[**index]),
                )
            })
            .map(|index| nodes[*index].as_str())
            .collect();
        if declared.len() > 1 {
            return Err(format!(
                "the connection graph holding {declared:?} has more than one root"
            ));
        }
        if let Some(root) = declared.first() {
            chosen.insert((*root).to_string(), true);
            continue;
        }
        // No declared root: the best potential one takes the part.
        let mut candidates: Vec<(i64, &str)> = part
            .iter()
            .filter_map(|index| {
                clauses.iter().find_map(|clause| match clause {
                    GraphClause::PotentialRoot(node, priority) if node == &nodes[*index] => {
                        Some((*priority, node.as_str()))
                    }
                    _ => None,
                })
            })
            .collect();
        candidates.sort();
        match candidates.first() {
            Some((_, root)) => {
                chosen.insert((*root).to_string(), true);
            }
            None => {
                return Err(format!(
                    "the connection graph holding `{}` has no root, so nothing says what the rest of it is measured against",
                    nodes[part[0]]
                ))
            }
        }
    }
    Ok(chosen)
}

/// Which nodes `Connections.rooted` answers `true` for, given the roots
/// already chosen, and a refusal for any the model asks about that have
/// no answer.
///
/// The graph is known here for the last time, so this is where a
/// `rooted` of a node the graph never held, or of one the branches do
/// not point away from exactly once, is refused rather than left to
/// answer `false` somewhere downstream.
pub(super) fn graph_rooted(
    clauses: &[GraphClause],
    connects: &[(String, bool, String, bool)],
    roots: &HashMap<String, bool>,
    model: &Model,
) -> Result<HashMap<String, bool>, String> {
    if clauses.is_empty() {
        return Ok(HashMap::new());
    }
    let depths = graph_depths(clauses, connects, roots);
    let answers = rooted_answers(clauses, &depths);
    let mut asked = Vec::new();
    for equation in model.equations.iter().chain(model.initial_equations.iter()) {
        nodes_asked_of_rooted(&equation.lhs, &mut asked);
        nodes_asked_of_rooted(&equation.rhs, &mut asked);
    }
    for node in asked {
        if !answers.contains_key(&node) {
            return Err(format!(
                "`Connections.rooted({node})` has no answer: `{node}` is not the near end \
                 of exactly one branch of the connection graph"
            ));
        }
    }
    Ok(answers)
}

/// The `rooted` answers alone, without the refusal scan: used on the
/// first pass, where the model is set aside and only the graph is kept.
/// The authoritative refusal happens on the second pass, in
/// `graph_rooted`, once the model is whole again.
pub(super) fn rooted_map(
    clauses: &[GraphClause],
    connects: &[(String, bool, String, bool)],
    roots: &HashMap<String, bool>,
) -> HashMap<String, bool> {
    if clauses.is_empty() {
        return HashMap::new();
    }
    let depths = graph_depths(clauses, connects, roots);
    rooted_answers(clauses, &depths)
}

/// Which nodes `Connections.rooted` answers `true` for, and which asked
/// nodes it must refuse.
///
/// `rooted(a)` is true when `a` is the end of its branch nearer the
/// root: the model writes `branch(a, b)` and asks `rooted(a)` to learn
/// which of `a` and `b` the graph settled above the other. So the
/// answer is `depth(a) < depth(b)` for the single branch that names `a`
/// first. A node that is first in no branch, or in more than one, has
/// no such answer, and neither does a node the graph never held - the
/// specification makes that an error, and answering `false` would be a
/// guess where a refusal is owed.
///
/// Only branches written out are read here, not connections: `rooted`
/// is a question about the overconstrained graph the `branch`
/// statements draw, which is where a loop is broken.
fn rooted_answers(clauses: &[GraphClause], depths: &HashMap<String, i64>) -> HashMap<String, bool> {
    let mut answers: HashMap<String, bool> = HashMap::new();
    let mut seen_first: HashMap<&str, usize> = HashMap::new();
    for clause in clauses {
        if let GraphClause::Branch(a, _) = clause {
            *seen_first.entry(a.as_str()).or_default() += 1;
        }
    }
    for clause in clauses {
        if let GraphClause::Branch(a, b) = clause {
            if seen_first.get(a.as_str()) != Some(&1) {
                continue;
            }
            if let (Some(da), Some(db)) = (depths.get(a), depths.get(b)) {
                answers.insert(a.clone(), da < db);
            }
        }
    }
    answers
}

/// Every node a `Connections.rooted` in the model asks about, so the
/// ones with no answer can be refused where the graph is still known.
fn nodes_asked_of_rooted(expr: &Expr, out: &mut Vec<String>) {
    if let Expr::Call(name, args) = expr {
        if name == "Connections.rooted" && args.len() == 1 {
            if let Expr::Ref(node) = &args[0] {
                out.push(node.clone());
            }
        }
    }
    let _ = expr.try_map_children(&mut |child| {
        nodes_asked_of_rooted(child, out);
        Ok::<Expr, ()>(child.clone())
    });
}

/// Answer `Connections.isRoot` and `Connections.rooted` from the roots
/// that were chosen.
pub(super) fn answer_graph_queries(
    expr: &Expr,
    roots: &HashMap<String, bool>,
    rooted: &HashMap<String, bool>,
    connected: &HashMap<String, f64>,
) -> Expr {
    let recur = |e: &Expr| answer_graph_queries(e, roots, rooted, connected);
    match expr {
        Expr::Call(name, args) if name == "Connections.isRoot" && args.len() == 1 => {
            match &args[0] {
                Expr::Ref(node) => Expr::Bool(roots.get(node).copied().unwrap_or(false)),
                _ => Expr::Call(name.clone(), args.iter().map(recur).collect()),
            }
        }
        Expr::Call(name, args) if name == "Connections.rooted" && args.len() == 1 => {
            // Answered from the branch the node is first in - which of
            // its two ends the graph rooted above the other. A node
            // with no answer is left as it stands here; it was already
            // refused where the graph was known, so it never reaches a
            // reader that would take a bare call for a value.
            match &args[0] {
                Expr::Ref(node) => match rooted.get(node) {
                    Some(value) => Expr::Bool(*value),
                    None => Expr::Call(name.clone(), args.iter().map(recur).collect()),
                },
                _ => Expr::Call(name.clone(), args.iter().map(recur).collect()),
            }
        }
        // `cardinality(c)` is how many `connect` equations name `c`,
        // and every one of them is already in hand. The specification
        // deprecates the operator and says it will be removed; it is
        // answered here because the specification still defines it.
        Expr::Call(name, args) if name == "cardinality" && args.len() == 1 => {
            // The count is kept under the name the array layer makes,
            // `inPort[1]`, and a condition that has not been through
            // that layer still holds the subscript apart.
            let port = match &args[0] {
                Expr::Ref(port) => Some(port.clone()),
                Expr::Index(inner, subscripts) => match (&**inner, subscripts.as_slice()) {
                    (Expr::Ref(port), [Expr::Number(at)]) => {
                        Some(format!("{port}[{}]", *at as i64))
                    }
                    _ => None,
                },
                _ => None,
            };
            match port {
                Some(port) => Expr::Number(connected.get(&port).copied().unwrap_or(0.0)),
                None => Expr::Call(name.clone(), args.iter().map(recur).collect()),
            }
        }
        // Everything else holds expressions and nothing this pass has
        // an opinion about, so the questions inside are answered
        // wherever they sit. The walk used to stop at the array forms,
        // which meant a `cardinality` written inside one went
        // unanswered; reaching them changes nothing for the models
        // that do not, and answers the question for the models that
        // do.
        _ => expr.map_children(&mut |child| recur(child)),
    }
}

/// Whether the record a graph node names replaces a loop-closing
/// connection with nothing at all.
///
/// A connection closing a loop owes `equalityConstraint(r1, r2)` in
/// place of the equality, and how many equations that is is the length
/// of the residue the function returns. The quasi-static reference
/// angle returns `Real residue[0]` - no equations, so the connection
/// simply goes. A multibody `Orientation` returns `residue[3]`, which
/// is three equations this compiler does not yet write: dropping the
/// equalities there would take equations away and put none back, and a
/// model short of equations is refused. So the tree is drawn only
/// where the residue is empty, and a record with a residue of its own
/// keeps the equalities it had until the constraint is written out.
pub(super) fn constraint_is_empty(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    member: &str,
) -> bool {
    // The member is a field path inside the connector -
    // `reference.gamma` - and the record is what the first part names.
    let Some(record) = member.split('.').next() else {
        return false;
    };
    let held = connector_members(registry, class);
    let Some(component) = held
        .iter()
        .find(|c| c.name.starts_with(&format!("{record}.")))
    else {
        return false;
    };
    // The declaration of the record itself, taken from the connector's
    // own text rather than from the spread fields.
    let of_record = |class: &ClassDef| -> Option<String> {
        class
            .components
            .iter()
            .find(|c| c.name == record)
            .map(|c| c.type_name.clone())
    };
    let type_name = match of_record(class) {
        Some(name) => name,
        None => component.type_name.clone(),
    };
    let Some(record_class) = lookup(registry, &type_name, &class.name, &class.imports) else {
        return false;
    };
    // The function is a class in its own right, registered under the
    // record's qualified name: `...Types.Reference.equalityConstraint`.
    let Some(constraint) = lookup(
        registry,
        &format!("{}.equalityConstraint", record_class.name),
        &record_class.name,
        &record_class.imports,
    ) else {
        return false;
    };
    // The residue is the function's output, and an output of no
    // elements is what says the connection owes nothing.
    constraint
        .components
        .iter()
        .filter(|c| c.causality == Causality::Output)
        .all(|c| {
            c.dimensions
                .iter()
                .any(|d| matches!(d, Expr::Number(n) if *n == 0.0))
        })
}

/// Whether a `connect` whose side was written as the name of a
/// component left out is dropped even where that side expanded to no
/// names. `OXIDELICA_NO_DISABLED_BY_NAME` closes the road, so that one
/// binary gives both numbers.
fn disabled_connects_open() -> bool {
    std::env::var_os("OXIDELICA_NO_DISABLED_BY_NAME").is_none()
}

/// Whether `inStream` of one element of an array stream member is read
/// through the member's declaration. `OXIDELICA_NO_ELEMENT_STREAMS`
/// closes the road, so that one binary gives both numbers.
fn element_streams_open() -> bool {
    std::env::var_os("OXIDELICA_NO_ELEMENT_STREAMS").is_none()
}

/// Whether an outside connector's stream member is given the equation
/// of MLS 15.2. `OXIDELICA_NO_OUTSIDE_STREAM` closes the road, so that
/// one binary gives both numbers.
pub(super) fn outside_stream_open() -> bool {
    std::env::var_os("OXIDELICA_NO_OUTSIDE_STREAM").is_none()
}

/// The specification's mix of what a node's ports push in: each value
/// weighed by `max(inflow, eps)` on both halves of the fraction, which
/// is the same floor `inStream` keeps and for the same reason.
fn weighted_mix(terms: Vec<(Expr, Expr)>) -> Expr {
    let sum = |terms: Vec<Expr>| {
        terms
            .into_iter()
            .reduce(|a, b| Expr::Bin(BinOp::Add, std::sync::Arc::new(a), std::sync::Arc::new(b)))
            .expect("a mix of at least one")
    };
    let weight = |inflow: &Expr| {
        Expr::Call(
            "max".to_string(),
            vec![inflow.clone(), Expr::Number(STREAM_EPS)],
        )
    };
    let numerator = sum(terms
        .iter()
        .map(|(inflow, value)| {
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(weight(inflow)),
                std::sync::Arc::new(value.clone()),
            )
        })
        .collect());
    let denominator = sum(terms.iter().map(|(inflow, _)| weight(inflow)).collect());
    Expr::Bin(
        BinOp::Div,
        std::sync::Arc::new(numerator),
        std::sync::Arc::new(denominator),
    )
}

/// The flow of `path` as it enters a set, by the side `path` stands on
/// in that set: an outside connector pushes in when its flow is
/// positive, an inside one when it is negative (9.1.2).
fn inflow_of(path: &str, outside: bool, flow_name: &str) -> Expr {
    let flow = Expr::Ref(format!("{path}.{flow_name}"));
    if outside {
        flow
    } else {
        Expr::Neg(std::sync::Arc::new(flow))
    }
}

/// What a connector hears through a stream member: the mix of what the
/// others push into the set it stands in as an inside connector, or its
/// own outflow where it has no such set or stands in it alone.
///
/// An other that is itself outside there is a port of the class the
/// connection was written in, and what comes in through it is what it
/// hears from its own parent's set, not its own outflow: 15.2 gives
/// `inStream(m.h) = inStream(c.h)` for one component behind one port.
/// Reading the port's outflow handed the component its own value back,
/// so a tank with a box drawn round it filled with what it held. Each
/// step goes one class up, so the walk ends at the top of the model.
///
/// `through` off reads every other's own outflow, as before.
fn heard_by(
    path: &str,
    member: &str,
    flow_name: &str,
    parent_set: &HashMap<String, Vec<(String, bool)>>,
    through: bool,
) -> Expr {
    let carried = |other: &(String, bool)| match other.1 && through {
        true => heard_by(&other.0, member, flow_name, parent_set, through),
        false => Expr::Ref(format!("{}.{member}", other.0)),
    };
    let rest: Vec<&(String, bool)> = parent_set
        .get(path)
        .map(|set| set.iter().filter(|m| m.0 != path).collect())
        .unwrap_or_default();
    match rest.as_slice() {
        [] => Expr::Ref(format!("{path}.{member}")),
        [one] => carried(one),
        _ => weighted_mix(
            rest.iter()
                .map(|o| (inflow_of(&o.0, o.1, flow_name), carried(o)))
                .collect(),
        ),
    }
}

/// Whether a stream is heard through the port of the class the reader
/// stands in. `OXIDELICA_NO_STREAM_THROUGH_PORT` closes the road, so
/// that one binary gives both numbers.
fn stream_through_port_open() -> bool {
    std::env::var_os("OXIDELICA_NO_STREAM_THROUGH_PORT").is_none()
}

/// The equations MLS 15.2 owes an outside connector's stream member.
///
/// A port of a class is outside in the set its own class joins it into,
/// and nothing inside the class writes its `h_outflow`: what it pushes
/// out to its parent is what the components inside push into it. So
/// each outside member of a set gets its outflow written as the mix of
/// what the others in that set push in - and an other that is itself an
/// outside port carries in, not its own outflow, which is the equation
/// being written beside this one, but what it hears from its parent's
/// set. Without that the two outside ports of a pass-through class
/// would each be defined by the other and nothing would define either.
///
/// `parent_set` maps a connector to the set it stands in as an inside
/// connector, which is the set of its parent. `element` is the
/// subscript of one element of an array member, or empty.
pub(super) fn outside_stream_equations(
    members: &[(&str, bool)],
    member: &str,
    flow_name: &str,
    element: &str,
    parent_set: &HashMap<String, Vec<(String, bool)>>,
) -> Vec<EquationItem> {
    let var = |path: &str| format!("{path}.{member}{element}");
    // What `path` pushes into a set it stands in as outside.
    let through = stream_through_port_open();
    let heard_from_above = |path: &str| -> Expr {
        heard_by(
            path,
            &format!("{member}{element}"),
            flow_name,
            parent_set,
            through,
        )
    };
    let carried = |o: &(&str, bool)| -> Expr {
        if o.1 {
            heard_from_above(o.0)
        } else {
            Expr::Ref(var(o.0))
        }
    };
    let mut equations = Vec::new();
    for (path, outside) in members {
        if !*outside {
            continue;
        }
        let others: Vec<&(&str, bool)> = members.iter().filter(|m| m.0 != *path).collect();
        let rhs = match others.as_slice() {
            [] => continue,
            [one] => carried(one),
            _ => weighted_mix(
                others
                    .iter()
                    .map(|o| (inflow_of(o.0, o.1, flow_name), carried(o)))
                    .collect(),
            ),
        };
        equations.push(EquationItem {
            lhs: Expr::Ref(var(path)),
            rhs,
            origin: String::new(),
        });
    }
    equations
}
/// Whether `inStream` weighs a neighbour by the side it stands on in
/// the set the two share, rather than by whether it is an outside
/// connector anywhere. `OXIDELICA_NO_STREAM_SIDE_BY_SET` closes the
/// road, so that one binary gives both numbers.
fn stream_side_by_set_open() -> bool {
    std::env::var_os("OXIDELICA_NO_STREAM_SIDE_BY_SET").is_none()
}

/// Whether the equation of 15.2 over an array stream member is written
/// element by element. `OXIDELICA_NO_OUTSIDE_STREAM_ELEMENTS` closes
/// the road, so that one binary gives both numbers.
fn outside_stream_elements_open() -> bool {
    std::env::var_os("OXIDELICA_NO_OUTSIDE_STREAM_ELEMENTS").is_none()
}

/// The subscripts under which the flat model carries a stream member:
/// one empty subscript for a scalar, every element for an array.
/// Asked of the first member of the set that carries it at all.
pub(super) fn stream_elements(
    members: &[(&str, bool)],
    member: &str,
    components: &[Component],
) -> Vec<String> {
    for (path, _) in members {
        let whole = format!("{path}.{member}");
        if components.iter().any(|c| c.name == whole) {
            return vec![String::new()];
        }
        if !outside_stream_elements_open() {
            continue;
        }
        let found: Vec<String> = components
            .iter()
            .filter_map(|c| c.name.strip_prefix(&whole))
            .filter(|rest| rest.starts_with('[') && !rest.contains('.'))
            .map(str::to_string)
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
    // Under the closed road an array member keeps its whole name, which
    // is what the flat model does not carry and the refusal names.
    match outside_stream_elements_open() {
        true => Vec::new(),
        false => vec![String::new()],
    }
}
