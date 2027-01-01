//! Expressions, in order of precedence, down to a primary.

use super::*;

impl Parser {
    pub(super) fn expr(&mut self) -> Result<Expr, ParseError> {
        if self.peek() == &Token::If {
            return self.if_expression();
        }
        let first = self.logical_or()?;
        // `a:b` and `a:step:b` are vector values. The colon does double
        // duty in the grammar; contexts that need a plain expression
        // (loop headers) take the range apart themselves.
        if self.peek() != &Token::Colon {
            return Ok(first);
        }
        self.bump();
        let second = self.logical_or()?;
        if self.peek() != &Token::Colon {
            return Ok(Expr::Range(
                std::sync::Arc::new(first),
                None,
                std::sync::Arc::new(second),
            ));
        }
        self.bump();
        let third = self.logical_or()?;
        Ok(Expr::Range(
            std::sync::Arc::new(first),
            Some(std::sync::Arc::new(second)),
            std::sync::Arc::new(third),
        ))
    }

    /// `if c then a {elseif c2 then b} else d` — becomes nested `If`s.
    pub(super) fn if_expression(&mut self) -> Result<Expr, ParseError> {
        self.expect(&Token::If, "if")?;
        self.if_body()
    }

    /// Shared body for if and elseif:
    /// `<condition> then <expression> (elseif … | else …)`.
    pub(super) fn if_body(&mut self) -> Result<Expr, ParseError> {
        let condition = self.expr()?;
        self.expect(&Token::Then, "then after condition")?;
        let then_branch = self.expr()?;
        let else_branch = match self.bump() {
            Token::ElseIf => self.if_body()?,
            Token::Else => self.expr()?,
            other => {
                return Err(self.err(format!("expected else/elseif, found `{other}`")));
            }
        };
        Ok(Expr::If(
            std::sync::Arc::new(condition),
            std::sync::Arc::new(then_branch),
            std::sync::Arc::new(else_branch),
        ))
    }

    pub(super) fn logical_or(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.logical_and()?;
        while self.peek() == &Token::Or {
            self.bump();
            let rhs = self.logical_and()?;
            lhs = Expr::Or(std::sync::Arc::new(lhs), std::sync::Arc::new(rhs));
        }
        Ok(lhs)
    }

    pub(super) fn logical_and(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.logical_not()?;
        while self.peek() == &Token::And {
            self.bump();
            let rhs = self.logical_not()?;
            lhs = Expr::And(std::sync::Arc::new(lhs), std::sync::Arc::new(rhs));
        }
        Ok(lhs)
    }

    pub(super) fn logical_not(&mut self) -> Result<Expr, ParseError> {
        if self.peek() == &Token::Not {
            self.bump();
            let inner = self.logical_not()?;
            return Ok(Expr::Not(std::sync::Arc::new(inner)));
        }
        self.relation()
    }

    pub(super) fn relation(&mut self) -> Result<Expr, ParseError> {
        let lhs = self.arith()?;
        let op = match self.peek() {
            Token::Lt => RelOp::Lt,
            Token::Le => RelOp::Le,
            Token::Gt => RelOp::Gt,
            Token::Ge => RelOp::Ge,
            Token::EqEq => RelOp::Eq,
            Token::Ne => RelOp::Ne,
            _ => return Ok(lhs),
        };
        self.bump();
        let rhs = self.arith()?;
        Ok(Expr::Rel(
            op,
            std::sync::Arc::new(lhs),
            std::sync::Arc::new(rhs),
        ))
    }

    pub(super) fn arith(&mut self) -> Result<Expr, ParseError> {
        // Unary sign at the addition level.
        let leading_neg = match self.peek() {
            Token::Minus => {
                self.bump();
                true
            }
            Token::Plus => {
                self.bump();
                false
            }
            _ => false,
        };
        let mut lhs = self.term()?;
        if leading_neg {
            lhs = Expr::Neg(std::sync::Arc::new(lhs));
        }
        loop {
            let (op, elementwise) = match self.peek() {
                Token::Plus => (BinOp::Add, false),
                Token::Minus => (BinOp::Sub, false),
                Token::DotPlus => (BinOp::Add, true),
                Token::DotMinus => (BinOp::Sub, true),
                _ => break,
            };
            self.bump();
            let rhs = self.term()?;
            lhs = if elementwise {
                Expr::Elementwise(op, std::sync::Arc::new(lhs), std::sync::Arc::new(rhs))
            } else {
                Expr::Bin(op, std::sync::Arc::new(lhs), std::sync::Arc::new(rhs))
            };
        }
        Ok(lhs)
    }

    pub(super) fn term(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.factor()?;
        loop {
            let (op, elementwise) = match self.peek() {
                Token::Star => (BinOp::Mul, false),
                Token::Slash => (BinOp::Div, false),
                Token::DotStar => (BinOp::Mul, true),
                Token::DotSlash => (BinOp::Div, true),
                _ => break,
            };
            self.bump();
            let rhs = self.factor()?;
            lhs = if elementwise {
                Expr::Elementwise(op, std::sync::Arc::new(lhs), std::sync::Arc::new(rhs))
            } else {
                Expr::Bin(op, std::sync::Arc::new(lhs), std::sync::Arc::new(rhs))
            };
        }
        Ok(lhs)
    }

    pub(super) fn factor(&mut self) -> Result<Expr, ParseError> {
        let base = self.primary()?;
        match self.peek() {
            Token::Caret => {
                self.bump();
                let exponent = self.primary()?;
                Ok(Expr::Bin(
                    BinOp::Pow,
                    std::sync::Arc::new(base),
                    std::sync::Arc::new(exponent),
                ))
            }
            Token::DotCaret => {
                self.bump();
                let exponent = self.primary()?;
                Ok(Expr::Elementwise(
                    BinOp::Pow,
                    std::sync::Arc::new(base),
                    std::sync::Arc::new(exponent),
                ))
            }
            _ => Ok(base),
        }
    }

    /// The iterators of a comprehension, the `for` already read.
    ///
    /// A comprehension may name several: `{f(i, j) for i in 1:n, j in
    /// 1:m}` is `{{f(i, j) for i in 1:n} for j in 1:m}`, m rows of n
    /// elements each. 10.4.1.2 spells the notation out by replacing each
    /// comma with `} for`, so the first iterator named is the innermost
    /// and they are wrapped in the order they are read.
    fn comprehension_over(&mut self, body: Expr) -> Result<Expr, ParseError> {
        let mut iterators = Vec::new();
        loop {
            let variable = self.ident("iterator variable")?;
            self.expect(&Token::In, "in after the iterator")?;
            iterators.push((variable, self.expr()?));
            match self.peek() {
                Token::Comma => {
                    self.bump();
                }
                _ => break,
            }
        }
        if super::old_array_reading() {
            iterators.reverse();
        }
        let mut built = body;
        for (variable, range) in iterators {
            built = Expr::Comprehension(
                std::sync::Arc::new(built),
                variable,
                std::sync::Arc::new(range),
            );
        }
        Ok(built)
    }

    pub(super) fn primary(&mut self) -> Result<Expr, ParseError> {
        if self.in_subscript && self.peek() == &Token::End {
            self.bump();
            return Ok(Expr::EndSubscript);
        }
        match self.peek().clone() {
            Token::Number(n) => {
                self.bump();
                Ok(Expr::Number(n))
            }
            Token::Str(text) => {
                self.bump();
                Ok(Expr::Str(text))
            }
            Token::True => {
                self.bump();
                Ok(Expr::Bool(true))
            }
            Token::False => {
                self.bump();
                Ok(Expr::Bool(false))
            }
            Token::LParen => {
                self.bump();
                let inner = self.expr()?;
                self.expect(&Token::RParen, "closing parenthesis")?;
                Ok(inner)
            }
            Token::LBrace => {
                self.bump();
                let mut items = Vec::new();
                if self.peek() != &Token::RBrace {
                    loop {
                        let item = self.expr()?;
                        // `{expr for i in range}` builds by iterating.
                        if items.is_empty() && self.peek() == &Token::For {
                            self.bump();
                            let built = self.comprehension_over(item)?;
                            self.expect(&Token::RBrace, "closing brace of a comprehension")?;
                            return Ok(built);
                        }
                        items.push(item);
                        match self.peek() {
                            Token::Comma => {
                                self.bump();
                            }
                            _ => break,
                        }
                    }
                }
                self.expect(&Token::RBrace, "closing brace of an array")?;
                Ok(Expr::Array(items))
            }
            Token::LBracket => {
                // `[a, b; c, d]`: a matrix by rows. A single row is a
                // row matrix; the semicolon starts the next row.
                self.bump();
                let mut rows = Vec::new();
                let mut row = Vec::new();
                loop {
                    row.push(self.expr()?);
                    match self.peek() {
                        Token::Comma => {
                            self.bump();
                        }
                        Token::Semi => {
                            self.bump();
                            rows.push(std::mem::take(&mut row));
                        }
                        Token::RBracket => {
                            self.bump();
                            rows.push(row);
                            break;
                        }
                        other => {
                            return Err(self.err(format!(
                                "expected `,`, `;` or `]` in a matrix, found `{other}`"
                            )))
                        }
                    }
                }
                Ok(Expr::MatrixRows(rows))
            }
            // `der` and `initial` are reserved words, and they are also
            // the operators they name. Reserving them stops a model
            // calling a variable `der`; being able to write `der(x)` is
            // the whole point of the word, so they take the call path
            // an ordinary name would.
            // `function f(A = A, w = w)` where a value is wanted: a
            // function with some of its arguments already given,
            // handed to something that will call it. It is read so
            // that the file it is written in can be read, and refused
            // where it is used - there is nothing here to pass a
            // function around in.
            Token::Function => {
                self.bump();
                let name = self.dotted_name("the function given as an argument")?;
                self.expect(
                    &Token::LParen,
                    "`(` after the function given as an argument",
                )?;
                let mut args = vec![Expr::Ref(name)];
                if self.peek() == &Token::RParen {
                    self.bump();
                } else {
                    loop {
                        let arg = if let Token::Ident(keyword) = self.peek() {
                            if self.peek_at(1) == &Token::Assign {
                                let keyword = keyword.clone();
                                self.bump();
                                self.bump();
                                Expr::NamedArg(keyword, std::sync::Arc::new(self.expr()?))
                            } else {
                                self.expr()?
                            }
                        } else {
                            self.expr()?
                        };
                        args.push(arg);
                        match self.bump() {
                            Token::Comma => continue,
                            Token::RParen => break,
                            other => {
                                return Err(self.err(format!(
                                    "expected `,` or `)` in the arguments given to a function, \
                                     found `{other}`"
                                )))
                            }
                        }
                    }
                }
                Ok(Expr::Call(PARTIAL_CALL.to_string(), args))
            }
            // `pure(f(x))` lets an `impure` function be called where only
            // a pure one may (12.3), and answers what the call does.
            Token::Pure if self.peek_at(1) == &Token::LParen => {
                self.bump();
                self.bump();
                let called = self.expr()?;
                self.expect(&Token::RParen, "closing parenthesis of `pure`")?;
                match called {
                    Expr::Call(..) => Ok(Expr::Call("pure".to_string(), vec![called])),
                    _ => Err(self.err("`pure` holds a call of a function".to_string())),
                }
            }
            Token::Der | Token::Initial => {
                let name = self.bump().to_string();
                self.expect(&Token::LParen, "`(` after the operator")?;
                let mut args = Vec::new();
                if self.peek() == &Token::RParen {
                    self.bump();
                } else {
                    loop {
                        args.push(self.expr()?);
                        match self.bump() {
                            Token::Comma => continue,
                            Token::RParen => break,
                            other => {
                                return Err(self.err(format!(
                                    "expected `,` or `)` in `{name}(...)`, found `{other}`"
                                )))
                            }
                        }
                    }
                }
                // `pair(x)[2]` - a call that answers with an array,
                // asked for one of its elements where it stands. The
                // grammar allows subscripts after any primary, and a
                // call is one.
                let called = Expr::Call(name, args);
                match self.peek() == &Token::LBracket {
                    true => Ok(Expr::Index(
                        std::sync::Arc::new(called),
                        self.subscript_list()?,
                    )),
                    false => Ok(called),
                }
            }
            Token::Ident(name) => {
                self.bump();
                if name == "time" {
                    return Ok(Expr::Time);
                }
                let mut name = name;
                while self.peek() == &Token::Dot {
                    self.bump();
                    name.push('.');
                    name.push_str(&self.ident("name after dot")?);
                }
                if self.peek() == &Token::LBracket {
                    let subscripts = self.subscript_list()?;
                    let indexed = Expr::Index(std::sync::Arc::new(Expr::Ref(name)), subscripts);
                    if self.peek() == &Token::Dot {
                        self.bump();
                        let mut path = self.ident("member after `.`")?;
                        while self.peek() == &Token::Dot {
                            self.bump();
                            path.push('.');
                            path.push_str(&self.ident("member after `.`")?);
                        }
                        let member = Expr::Member(std::sync::Arc::new(indexed), path);
                        // The member may be an array of its own:
                        // `medium[i].Xi[1]` reads one mass fraction of
                        // one of several media.
                        if self.peek() != &Token::LBracket {
                            return Ok(member);
                        }
                        self.bump();
                        let mut inner = Vec::new();
                        loop {
                            inner.push(self.subscript()?);
                            match self.bump() {
                                Token::Comma => continue,
                                Token::RBracket => break,
                                other => {
                                    return Err(self.err(format!(
                                        "expected `,` or `]` in a subscript, found `{other}`"
                                    )))
                                }
                            }
                        }
                        // And that may be reached into again:
                        // `q[1].pin[1].v` is one signal of one pin of
                        // one of several plugs, which is how the
                        // polyphase library writes a subsystem.
                        let mut reached = Expr::Index(std::sync::Arc::new(member), inner);
                        loop {
                            if self.peek() == &Token::Dot {
                                self.bump();
                                let mut path = self.ident("member after `.`")?;
                                while self.peek() == &Token::Dot {
                                    self.bump();
                                    path.push('.');
                                    path.push_str(&self.ident("member after `.`")?);
                                }
                                reached = Expr::Member(std::sync::Arc::new(reached), path);
                                continue;
                            }
                            if self.peek() == &Token::LBracket {
                                reached = Expr::Index(
                                    std::sync::Arc::new(reached),
                                    self.subscript_list()?,
                                );
                                continue;
                            }
                            break;
                        }
                        return Ok(reached);
                    }
                    return Ok(indexed);
                }
                // A call may be qualified: `Lib.reverse(v)` names a
                // function the way everything else is named.
                if self.peek() == &Token::LParen {
                    self.bump();
                    let mut args = Vec::new();
                    if self.peek() != &Token::RParen {
                        loop {
                            // `precision = 6`: an argument passed by
                            // name. One token of lookahead tells it
                            // from an expression starting with a name.
                            let arg = if let Token::Ident(keyword) = self.peek() {
                                if self.peek_at(1) == &Token::Assign {
                                    let keyword = keyword.clone();
                                    self.bump();
                                    self.bump();
                                    Expr::NamedArg(keyword, std::sync::Arc::new(self.expr()?))
                                } else {
                                    self.expr()?
                                }
                            } else {
                                self.expr()?
                            };
                            // `sum(expr for i in range)`: the reduction
                            // form is the comprehension passed whole.
                            if args.is_empty() && self.peek() == &Token::For {
                                self.bump();
                                args.push(self.comprehension_over(arg)?);
                                break;
                            }
                            args.push(arg);
                            match self.peek() {
                                Token::Comma => {
                                    self.bump();
                                }
                                _ => break,
                            }
                        }
                    }
                    self.expect(&Token::RParen, "closing parenthesis of call")?;
                    // `pair(x)[2]` - a call that answers with an array,
                    // asked for one of its elements where it stands.
                    // The grammar allows subscripts after any primary,
                    // and a call is one.
                    let called = Expr::Call(name, args);
                    match self.peek() == &Token::LBracket {
                        true => Ok(Expr::Index(
                            std::sync::Arc::new(called),
                            self.subscript_list()?,
                        )),
                        false => Ok(called),
                    }
                } else {
                    Ok(Expr::Ref(name))
                }
            }
            // `.asin(u)` - a name looked up from the top of the tree
            // rather than from here. A library writing its own `asin`
            // says `.asin` inside it for the language's operator, and
            // the dot is what tells the two apart. It is kept on the
            // name and read where the name is resolved.
            Token::Dot if matches!(self.peek_at(1), Token::Ident(_)) => {
                self.bump();
                Ok(match self.primary()? {
                    Expr::Ref(name) => Expr::Ref(format!(".{name}")),
                    Expr::Call(name, args) => Expr::Call(format!(".{name}"), args),
                    other => other,
                })
            }
            other => Err(self.err(format!("unexpected token in expression: `{other}`"))),
        }
    }

    /// One subscript: an expression, a bare `:` for the whole
    /// dimension, or `end` for its length.
    /// The subscripts of one `[...]`, the bracket already ahead.
    fn subscript_list(&mut self) -> Result<Vec<Expr>, ParseError> {
        self.bump();
        let mut subscripts = Vec::new();
        loop {
            subscripts.push(self.subscript()?);
            match self.bump() {
                Token::Comma => continue,
                Token::RBracket => break,
                other => {
                    return Err(self.err(format!(
                        "expected `,` or `]` in a subscript, found `{other}`"
                    )))
                }
            }
        }
        Ok(subscripts)
    }

    pub(super) fn subscript(&mut self) -> Result<Expr, ParseError> {
        if self.peek() == &Token::Colon {
            self.bump();
            return Ok(Expr::ColonSubscript);
        }
        // `end` may sit inside arithmetic (`end - 1`), so the whole
        // subscript parses as an expression with the keyword allowed.
        let outer = self.in_subscript;
        self.in_subscript = true;
        let parsed = self.expr();
        self.in_subscript = outer;
        parsed
    }

    /// A dotted class name: `Modelica.Electrical.Analog.Basic.Resistor`.
    pub(super) fn dotted_name(&mut self, context: &str) -> Result<String, ParseError> {
        // A leading dot says the name is looked up from the top of the
        // tree: `inner .Modelica.Blocks.Noise.GlobalSeed seed;` reaches
        // the library's class and not whatever the enclosing packages
        // happen to call the same thing. The dot stays on the name and
        // is read where the name is resolved.
        let mut name = if self.peek() == &Token::Dot {
            self.bump();
            format!(".{}", self.ident(context)?)
        } else {
            self.ident(context)?
        };
        while self.peek() == &Token::Dot {
            self.bump();
            name.push('.');
            name.push_str(&self.ident(context)?);
        }
        Ok(name)
    }

    pub(super) fn number_literal(&mut self) -> Result<f64, ParseError> {
        let negative = if self.peek() == &Token::Minus {
            self.bump();
            true
        } else {
            false
        };
        match self.bump() {
            Token::Number(n) => Ok(if negative { -n } else { n }),
            other => Err(self.err(format!("expected a number, found `{other}`"))),
        }
    }

    // --- expressions ---
    // Hierarchy per the Modelica specification:
    // expr -> if | logical_or; or -> and -> not -> relation -> arithmetic.
}
