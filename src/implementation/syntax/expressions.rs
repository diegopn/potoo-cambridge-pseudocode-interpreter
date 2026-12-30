use super::super::model::*;
use super::super::normalize;
use super::lexer::lex;
use super::{diag, eq};

pub(super) struct ExprParser {
    tokens: Vec<Token>,
    at: usize,
    line: usize,
}
impl ExprParser {
    pub(super) fn parse(source: &str, line: usize) -> Result<Expr, Diagnostic> {
        let mut parser = Self {
            tokens: lex(source, line)?,
            at: 0,
            line,
        };
        let expression = parser.expression(0)?;
        if parser.current().kind != Tk::Eof {
            return Err(parser.error("unexpected text after expression"));
        }
        Ok(expression)
    }
    fn expression(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        let mut left = self.prefix()?;
        loop {
            if self.current().kind == Tk::LBracket {
                self.at += 1;
                let mut indices = Vec::new();
                loop {
                    indices.push(self.expression(0)?);
                    if self.take(&Tk::Comma) {
                        continue;
                    }
                    break;
                }
                self.expect(Tk::RBracket, "expected `]`")?;
                left = match left {
                    Expr::Variable(name) => Expr::Index(name, indices),
                    base => Expr::NestedIndex(Box::new(base), indices),
                };
                continue;
            }
            if self.take(&Tk::Dot) {
                let token = self.current().clone();
                let Tk::Name(field) = token.kind else {
                    return Err(self.error("expected a field or method name after `.`"));
                };
                self.at += 1;
                let name = normalize(&field);
                if self.take(&Tk::LParen) {
                    left = Expr::MethodCall(Box::new(left), name, self.argument_list()?);
                } else {
                    left = Expr::Field(Box::new(left), name);
                }
                continue;
            }
            if self.take(&Tk::Caret) {
                left = Expr::Dereference(Box::new(left));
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
            let right = self.expression(precedence + 1)?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        Ok(left)
    }
    fn prefix(&mut self) -> Result<Expr, Diagnostic> {
        let token_column = self.current().column;
        match self.take_current_kind() {
            Tk::Integer(n) => Ok(Expr::Integer(n)),
            Tk::Real(n) => Ok(Expr::Real(n)),
            Tk::Character(c) => Ok(Expr::Character(c)),
            Tk::String(s) => Ok(Expr::String(s)),
            Tk::Date(date) => Ok(Expr::Date(date)),
            Tk::Caret => Ok(Expr::AddressOf(Box::new(self.expression(7)?))),
            Tk::Name(name) if eq(&name, "TRUE") => Ok(Expr::Boolean(true)),
            Tk::Name(name) if eq(&name, "FALSE") => Ok(Expr::Boolean(false)),
            Tk::Name(name) if eq(&name, "NEW") => {
                let class = self.current().clone();
                let Tk::Name(class_name) = class.kind else {
                    return Err(self.error("NEW requires a class name"));
                };
                self.at += 1;
                self.expect(Tk::LParen, "NEW requires parentheses")?;
                Ok(Expr::New(normalize(&class_name), self.argument_list()?))
            }
            Tk::Name(name) if eq(&name, "NOT") => {
                Ok(Expr::Unary(Unary::Not, Box::new(self.expression(7)?)))
            }
            Tk::Name(name) if eq(&name, "DIV") || eq(&name, "MOD") => Err(diag(
                self.line,
                token_column,
                "binary operator missing left operand",
            )),
            Tk::Name(name) => {
                if self.take(&Tk::LParen) {
                    let mut args = Vec::new();
                    if self.current().kind != Tk::RParen {
                        loop {
                            args.push(self.expression(0)?);
                            if self.take(&Tk::Comma) {
                                continue;
                            }
                            break;
                        }
                    }
                    self.expect(Tk::RParen, "expected `)`")?;
                    Ok(Expr::Call(name, args))
                } else {
                    Ok(Expr::Variable(name))
                }
            }
            Tk::Minus => Ok(Expr::Unary(Unary::Negate, Box::new(self.expression(7)?))),
            Tk::LParen => {
                let expr = self.expression(0)?;
                self.expect(Tk::RParen, "expected `)`")?;
                Ok(expr)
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
    fn argument_list(&mut self) -> Result<Vec<Expr>, Diagnostic> {
        let mut args = Vec::new();
        if self.current().kind != Tk::RParen {
            loop {
                args.push(self.expression(0)?);
                if self.take(&Tk::Comma) {
                    continue;
                }
                break;
            }
        }
        self.expect(Tk::RParen, "expected `)`")?;
        Ok(args)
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
