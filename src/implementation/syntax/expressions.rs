use super::super::model::*;
use super::super::normalize;
use super::super::runtime::stack;
use super::lexer::lex;
use super::{diag, eq};

// Bound both parser recursion and the depth of the resulting expression tree.
pub(super) const MAX_NESTING: usize = 32;
type Node = (Expr, usize);

pub(super) struct ExprParser {
    tokens: Vec<Token>,
    at: usize,
    line: usize,
    depth: usize,
    stack_bounds: Option<stack::Bounds>,
}

impl ExprParser {
    pub(super) fn parse(source: &str, line: usize) -> Result<Expr, Diagnostic> {
        let mut parser = Self {
            tokens: lex(source, line)?,
            at: 0,
            line,
            depth: 0,
            stack_bounds: stack::current_stack_bounds(),
        };
        let (expression, _) = parser.expression(0)?;
        if parser.current().kind != Tk::Eof {
            return Err(parser.error("unexpected text after expression"));
        }
        Ok(expression)
    }

    fn node(&self, expression: Expr, depth: usize) -> Result<Node, Diagnostic> {
        if depth > MAX_NESTING {
            return Err(self.error("expression nesting limit exceeded"));
        }
        Ok((expression, depth))
    }

    fn expression(&mut self, min: u8) -> Result<Node, Diagnostic> {
        if self.depth >= MAX_NESTING
            || self
                .stack_bounds
                .is_some_and(|bounds| !stack::has_space(Some(bounds)))
        {
            return Err(self.error("expression nesting limit exceeded"));
        }
        self.depth += 1;
        let result = self.expression_inner(min);
        self.depth -= 1;
        result
    }

    fn expression_inner(&mut self, min: u8) -> Result<Node, Diagnostic> {
        let (mut left, mut depth) = self.prefix()?;
        loop {
            if self.current().kind == Tk::LBracket {
                self.at += 1;
                let mut indices = Vec::new();
                let mut index_depth = 0;
                loop {
                    let (index, child_depth) = self.expression(0)?;
                    indices.push(index);
                    index_depth = index_depth.max(child_depth);
                    if self.take(&Tk::Comma) {
                        continue;
                    }
                    break;
                }
                self.expect(Tk::RBracket, "expected `]`")?;
                let expression = match left {
                    Expr::Variable(name) => Expr::Index(name, indices),
                    base => Expr::NestedIndex(Box::new(base), indices),
                };
                (left, depth) = self.node(expression, 1 + depth.max(index_depth))?;
                continue;
            }
            if self.take(&Tk::Dot) {
                let token = self.current().clone();
                let Tk::Name(field) = token.kind else {
                    return Err(self.error("expected a field or method name after `.`"));
                };
                self.at += 1;
                let name = normalize(&field);
                let (expression, child_depth) = if self.take(&Tk::LParen) {
                    let (args, args_depth) = self.argument_list()?;
                    (
                        Expr::MethodCall(Box::new(left), name, args),
                        depth.max(args_depth),
                    )
                } else {
                    (Expr::Field(Box::new(left), name), depth)
                };
                (left, depth) = self.node(expression, 1 + child_depth)?;
                continue;
            }
            if self.take(&Tk::Caret) {
                (left, depth) = self.node(Expr::Dereference(Box::new(left)), depth + 1)?;
                continue;
            }
            let Some((op, precedence)) = self.operator() else {
                break;
            };
            if precedence < min {
                break;
            }
            self.at += 1;
            if matches!(self.current().kind, Tk::Plus | Tk::Minus) {
                return Err(self.error(
                    "parenthesize a signed operand after a binary operator, for example 3 + (-2)",
                ));
            }
            let (right, right_depth) = self.expression(precedence + 1)?;
            (left, depth) = self.node(
                Expr::Binary(Box::new(left), op, Box::new(right)),
                1 + depth.max(right_depth),
            )?;
        }
        Ok((left, depth))
    }

    fn prefix(&mut self) -> Result<Node, Diagnostic> {
        let token_column = self.current().column;
        match self.take_current_kind() {
            Tk::Integer(n) => Ok((Expr::Integer(n), 1)),
            Tk::Real(n) => Ok((Expr::Real(n), 1)),
            Tk::Character(c) => Ok((Expr::Character(c), 1)),
            Tk::String(s) => Ok((Expr::String(s), 1)),
            Tk::Date(date) => Ok((Expr::Date(date), 1)),
            Tk::Caret => {
                let (value, depth) = self.expression(7)?;
                self.node(Expr::AddressOf(Box::new(value)), depth + 1)
            }
            Tk::Name(name) if eq(&name, "TRUE") => Ok((Expr::Boolean(true), 1)),
            Tk::Name(name) if eq(&name, "FALSE") => Ok((Expr::Boolean(false), 1)),
            Tk::Name(name) if eq(&name, "NEW") => {
                let class = self.current().clone();
                let Tk::Name(class_name) = class.kind else {
                    return Err(self.error("NEW requires a class name"));
                };
                self.at += 1;
                self.expect(Tk::LParen, "NEW requires parentheses")?;
                let (args, depth) = self.argument_list()?;
                self.node(Expr::New(normalize(&class_name), args), depth + 1)
            }
            Tk::Name(name) if eq(&name, "NOT") => {
                let (value, depth) = self.expression(7)?;
                self.node(Expr::Unary(Unary::Not, Box::new(value)), depth + 1)
            }
            Tk::Name(name) if eq(&name, "DIV") || eq(&name, "MOD") => Err(diag(
                self.line,
                token_column,
                "binary operator missing left operand",
            )),
            Tk::Name(name) => {
                if self.take(&Tk::LParen) {
                    let (args, depth) = self.argument_list()?;
                    self.node(Expr::Call(name, args), depth + 1)
                } else {
                    Ok((Expr::Variable(name), 1))
                }
            }
            Tk::Minus => {
                let (value, depth) = self.expression(7)?;
                self.node(Expr::Unary(Unary::Negate, Box::new(value)), depth + 1)
            }
            Tk::LParen => {
                let expression = self.expression(0)?;
                self.expect(Tk::RParen, "expected `)`")?;
                Ok(expression)
            }
            _ => Err(Diagnostic {
                span: Span {
                    line: self.line,
                    column: token_column,
                },
                message: "expected expression".into(),
            }),
        }
    }
    fn operator(&self) -> Option<(Op, u8)> {
        let op = match &self.current().kind {
            Tk::Name(s) if eq(s, "OR") => (Op::Or, 1),
            Tk::Name(s) if eq(s, "AND") => (Op::And, 2),
            Tk::Name(s) if eq(s, "DIV") => (Op::IntDiv, 5),
            Tk::Name(s) if eq(s, "MOD") => (Op::Mod, 5),
            Tk::Eq => (Op::Eq, 3),
            Tk::Ne => (Op::Ne, 3),
            Tk::Lt => (Op::Lt, 3),
            Tk::Le => (Op::Le, 3),
            Tk::Gt => (Op::Gt, 3),
            Tk::Ge => (Op::Ge, 3),
            Tk::Plus => (Op::Add, 4),
            Tk::Minus => (Op::Sub, 4),
            Tk::Ampersand => (Op::Concat, 4),
            Tk::Star => (Op::Mul, 5),
            Tk::Slash => (Op::Div, 5),
            _ => return None,
        };
        Some(op)
    }
    fn argument_list(&mut self) -> Result<(Vec<Expr>, usize), Diagnostic> {
        let mut args = Vec::new();
        let mut depth = 0;
        if self.current().kind != Tk::RParen {
            loop {
                let (argument, child_depth) = self.expression(0)?;
                args.push(argument);
                depth = depth.max(child_depth);
                if self.take(&Tk::Comma) {
                    continue;
                }
                break;
            }
        }
        self.expect(Tk::RParen, "expected `)`")?;
        Ok((args, depth))
    }
    fn current(&self) -> &Token {
        &self.tokens[self.at.min(self.tokens.len() - 1)]
    }
    fn take_current_kind(&mut self) -> Tk {
        let at = self.at;
        self.at += 1;
        std::mem::replace(&mut self.tokens[at].kind, Tk::Eof)
    }
    fn take(&mut self, expected: &Tk) -> bool {
        if std::mem::discriminant(&self.current().kind) == std::mem::discriminant(expected) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, expected: Tk, message: &str) -> Result<(), Diagnostic> {
        if self.take(&expected) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }
    fn error(&self, message: &str) -> Diagnostic {
        diag(self.line, self.current().column, message)
    }
}
