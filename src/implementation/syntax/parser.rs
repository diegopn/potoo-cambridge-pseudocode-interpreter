struct ExprParser {
    tokens: Vec<Token>,
    at: usize,
    line: usize,
}
impl ExprParser {
    fn parse(source: &str, line: usize) -> Result<Expr, Diagnostic> {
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
            Tk::Caret => {
                Ok(Expr::AddressOf(Box::new(self.expression(7)?)))
            }
            Tk::Name(name) if eq(&name, "TRUE") => {
                Ok(Expr::Boolean(true))
            }
            Tk::Name(name) if eq(&name, "FALSE") => {
                Ok(Expr::Boolean(false))
            }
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
            Tk::Name(name) if eq(&name, "DIV") || eq(&name, "MOD") => {
                Err(diag(
                    self.line,
                    token_column,
                    "binary operator missing left operand",
                ))
            }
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
            Tk::Minus => {
                Ok(Expr::Unary(Unary::Negate, Box::new(self.expression(7)?)))
            }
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

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}
fn diag(line: usize, column: usize, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        span: Span { line, column },
        message: message.into(),
    }
}

struct Parser {
    lines: Vec<(usize, std::sync::Arc<str>)>,
    at: usize,
    routine_body_depth: usize,
    variables: HashMap<String, Value>,
    constants: HashMap<String, Value>,
    types: HashMap<String, Value>,
    routines: HashMap<String, Routine>,
    classes: HashMap<String, ClassDef>,
}

fn trim_source_line(source: &str) -> &str {
    let bytes = source.as_bytes();
    let has_ascii_whitespace_at_edge = bytes
        .first()
        .is_some_and(|byte| byte.is_ascii_whitespace())
        || bytes
            .last()
            .is_some_and(|byte| byte.is_ascii_whitespace());

    if has_ascii_whitespace_at_edge {
        source.trim_ascii().trim()
    } else {
        source.trim()
    }
}

#[cfg(test)]
mod whitespace_tests {
    use super::trim_source_line;

    #[test]
    fn line_trimming_matches_unicode_whitespace_semantics() {
        for source in [
            " \tDECLARE value : INTEGER \r\n",
            "\u{2003}DECLARE value : INTEGER\u{00a0}",
            " \u{2003}DECLARE value : INTEGER\u{00a0}\t",
            "\u{2003} \t",
        ] {
            assert_eq!(trim_source_line(source), source.trim());
        }
    }
}

pub fn parse(source: &str, edition: Edition) -> Result<Program, Vec<Diagnostic>> {
    let lines = source
        .lines()
        .enumerate()
        .filter_map(|(i, raw)| {
            let line = trim_source_line(strip_comment(raw));
            (!line.is_empty()).then(|| (i + 1, std::sync::Arc::<str>::from(line)))
        })
        .collect::<Vec<_>>();
    let mut parser = Parser {
        lines,
        at: 0,
        routine_body_depth: 0,
        variables: HashMap::new(),
        constants: HashMap::new(),
        types: HashMap::new(),
        routines: HashMap::new(),
        classes: HashMap::new(),
    };
    let mut body = Vec::new();
    while parser.at < parser.lines.len() {
        let (line, text) = parser.lines[parser.at].clone();
        if starts_with_ascii_case(&text, "DECLARE ") {
            parser.at += 1;
            parser.declare(&text[8..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "TYPE ") {
            parser.type_definition(line, &text).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "CLASS ") {
            parser.class_definition(line, &text).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "DEFINE ") {
            parser.define(&text[7..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "CONSTANT ") {
            parser.at += 1;
            parser.constant(&text[9..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "PROCEDURE ")
            || starts_with_ascii_case(&text, "FUNCTION ")
        {
            let routine = parser.routine(line, &text).map_err(|e| vec![e])?;
            let key = normalize(&routine.name);
            if parser.routines.insert(key.clone(), routine).is_some() {
                return Err(vec![diag(
                    line,
                    1,
                    format!("routine `{key}` is defined more than once"),
                )]);
            }
        } else {
            parser.at += 1;
            body.push(parser.statement(line, &text).map_err(|e| vec![e])?);
        }
    }
    Ok(Program {
        edition,
        variables: parser.variables,
        constants: parser.constants,
        types: parser.types,
        routines: parser.routines,
        classes: parser.classes,
        body,
    })
}

pub fn check(program: &Program) -> Result<(), Vec<Diagnostic>> {
    let mut routines = program.routines.values().collect::<Vec<_>>();
    routines.extend(
        program
            .classes
            .values()
            .flat_map(|class| class.methods.values().map(|method| &method.routine)),
    );
    for routine in routines {
        let mut declared = Vec::new();
        for parameter in &routine.parameters {
            let name = normalize(&parameter.name);
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!("identifier `{}` is declared more than once", parameter.name),
                )]);
            }
            declared.push(name);
        }
        for (name, _) in declared_local_initializers(&routine.body) {
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!(
                        "identifier `{name}` is declared more than once in routine `{}`",
                        routine.name
                    ),
                )]);
            }
            declared.push(name);
        }
        for (name, _) in declared_local_constants(&routine.body) {
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!(
                        "identifier `{name}` is declared more than once in routine `{}`",
                        routine.name
                    ),
                )]);
            }
            declared.push(name);
        }
        if routine.return_type.is_some() && !contains_return(&routine.body) {
            return Err(vec![diag(
                routine.line,
                1,
                format!("function `{}` has no RETURN statement", routine.name),
            )]);
        }
    }
    Ok(())
}

fn contains_return(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Return(_) => true,
        Stmt::If(_, a, b) => contains_return(a) || contains_return(b),
        Stmt::Case(_, arms) => arms.iter().any(|arm| contains_return(&arm.body)),
        Stmt::For(_, _, _, _, b) | Stmt::While(_, b) | Stmt::Repeat(b, _) => contains_return(b),
        _ => false,
    })
}

fn strip_comment(source: &str) -> &str {
    let bytes = source.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            if quote == Some(bytes[i]) && bytes.get(i + 1) == Some(&bytes[i]) {
                i += 2;
                continue;
            }
            quote = if quote == Some(bytes[i]) {
                None
            } else if quote.is_none() {
                Some(bytes[i])
            } else {
                quote
            };
        } else if quote.is_none() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            return &source[..i];
        }
        i += 1;
    }
    source
}

fn starts_with_ascii_case(source: &str, prefix: &str) -> bool {
    source
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn find_ascii_case(source: &str, needle: &str) -> Option<usize> {
    source.char_indices().find_map(|(byte, _)| {
        source
            .get(byte..)?
            .get(..needle.len())
            .filter(|candidate| candidate.eq_ignore_ascii_case(needle))
            .map(|_| byte)
    })
}

fn normalize(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn is_terminator(source: &str, keyword: &str) -> bool {
    if eq(source, keyword) {
        return true;
    }
    if !matches!(keyword, "NEXT" | "UNTIL") {
        return false;
    }
    source
        .to_ascii_uppercase()
        .strip_prefix(keyword)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|character| character.is_whitespace())
}

impl Parser {
    fn declare(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let (name, value) = parse_declaration(source, line, &self.types)?;
        let key = name.clone();
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 9, format!("`{name}` is already declared")));
        }
        self.variables.insert(key, value);
        Ok(())
    }

    fn type_definition(&mut self, line: usize, header: &str) -> Result<(), Diagnostic> {
        let definition = header[5..].trim();
        let (type_name, assigned_type) = match definition.split_once('=') {
            Some((name, values)) => (name.trim(), Some(values.trim())),
            None => (definition, None),
        };
        if !valid_identifier(type_name) {
            return Err(diag(line, 6, "invalid type name"));
        }
        let key = normalize(type_name);
        if self.types.contains_key(&key) {
            return Err(diag(
                line,
                6,
                format!("type `{type_name}` is already defined"),
            ));
        }
        if let Some(assigned_type) = assigned_type {
            let upper_assigned_type = assigned_type.to_ascii_uppercase();
            if let Some(pointed_type_name) = assigned_type.strip_prefix('^') {
                let pointed_type_name = pointed_type_name.trim();
                let pointed_type =
                    default_value(pointed_type_name, &self.types).ok_or_else(|| {
                        diag(
                            line,
                            6,
                            format!("unsupported pointer target type `{pointed_type_name}`"),
                        )
                    })?;
                self.types.insert(
                    key,
                    Value::Pointer {
                        type_name: normalize(type_name),
                        target_type: value_type_signature(&pointed_type),
                        address: None,
                    },
                );
                self.at += 1;
                return Ok(());
            }
            if upper_assigned_type.starts_with("SET OF ") {
                let element_type_name = assigned_type[7..].trim();
                let element_type =
                    default_value(element_type_name, &self.types).ok_or_else(|| {
                        diag(
                            line,
                            6,
                            format!("unsupported set element type `{element_type_name}`"),
                        )
                    })?;
                self.types.insert(
                    key,
                    Value::Set {
                        type_name: normalize(type_name),
                        element_type: Box::new(element_type),
                        values: Vec::new(),
                    },
                );
                self.at += 1;
                return Ok(());
            }
            let values = assigned_type
                .strip_prefix('(')
                .and_then(|values| values.strip_suffix(')'))
                .ok_or_else(|| diag(line, 6, "enumerated TYPE requires `(value1, value2, ...)`"))?;
            let mut members = Vec::new();
            for value in split_commas(values) {
                let member = value.trim();
                if !valid_identifier(member) {
                    return Err(diag(
                        line,
                        6,
                        format!("invalid enumerated value `{member}`"),
                    ));
                }
                let member_key = normalize(member);
                if members
                    .iter()
                    .any(|(existing, _): &(String, String)| existing == &member_key)
                {
                    return Err(diag(
                        line,
                        6,
                        format!("enumerated value `{member}` is repeated"),
                    ));
                }
                if self.variables.contains_key(&member_key)
                    || self.constants.contains_key(&member_key)
                {
                    return Err(diag(
                        line,
                        6,
                        format!("enumerated value `{member}` is already declared"),
                    ));
                }
                members.push((member_key, member.to_owned()));
            }
            let Some((_, first)) = members.first() else {
                return Err(diag(
                    line,
                    6,
                    "enumerated TYPE must include at least one value",
                ));
            };
            let type_name = normalize(type_name);
            let enum_members = members
                .iter()
                .map(|(_, member)| member.clone())
                .collect::<Vec<_>>();
            self.types.insert(
                key,
                Value::Enumeration {
                    type_name: type_name.clone(),
                    member: first.clone(),
                    ordinal: 0,
                    members: enum_members.clone(),
                },
            );
            for (ordinal, (member_key, member)) in members.into_iter().enumerate() {
                self.constants.insert(
                    member_key,
                    Value::Enumeration {
                        type_name: type_name.clone(),
                        member,
                        ordinal,
                        members: enum_members.clone(),
                    },
                );
            }
            self.at += 1;
            return Ok(());
        }

        self.at += 1;
        let mut fields = Vec::new();
        while self.at < self.lines.len() {
            let (field_line, source) = self.lines[self.at].clone();
            if eq(&source, "ENDTYPE") {
                self.at += 1;
                if fields.is_empty() {
                    return Err(diag(line, 1, "record type must declare at least one field"));
                }
                self.types.insert(
                    key,
                    Value::Record {
                        type_name: normalize(type_name),
                        fields,
                    },
                );
                return Ok(());
            }
            let upper = source.to_ascii_uppercase();
            if !upper.starts_with("DECLARE ") {
                return Err(diag(
                    field_line,
                    1,
                    "record fields must use `DECLARE name : type`",
                ));
            }
            let (field_name, value) = parse_declaration(&source[8..], field_line, &self.types)?;
            if fields.iter().any(|(name, _)| name == &field_name) {
                return Err(diag(
                    field_line,
                    9,
                    format!("record field `{field_name}` is already declared"),
                ));
            }
            fields.push((field_name, value));
            self.at += 1;
        }
        Err(diag(line, 1, "record type is missing ENDTYPE"))
    }

    fn class_definition(&mut self, line: usize, header: &str) -> Result<(), Diagnostic> {
        let declaration = header[6..].trim();
        let upper = declaration.to_ascii_uppercase();
        let inherits_at = upper.find(" INHERITS ");
        let (name, parent) = if let Some(position) = inherits_at {
            (
                declaration[..position].trim(),
                Some(normalize(declaration[position + 10..].trim())),
            )
        } else {
            (declaration, None)
        };
        if !valid_identifier(name) {
            return Err(diag(line, 7, "invalid class name"));
        }
        let class_name = normalize(name);
        if self.classes.contains_key(&class_name) || self.types.contains_key(&class_name) {
            return Err(diag(line, 7, format!("type `{name}` is already defined")));
        }
        let mut fields = if let Some(parent_name) = &parent {
            self.classes
                .get(parent_name)
                .map(|class| class.fields.clone())
                .ok_or_else(|| diag(line, 7, format!("unknown parent class `{parent_name}`")))?
        } else {
            Vec::new()
        };
        let mut methods = HashMap::new();
        self.at += 1;
        while self.at < self.lines.len() {
            let (member_line, source) = self.lines[self.at].clone();
            if eq(&source, "ENDCLASS") {
                self.at += 1;
                let object = Value::Object {
                    class_name: class_name.clone(),
                    fields: fields
                        .iter()
                        .map(|field| (field.name.clone(), field.value.clone()))
                        .collect(),
                };
                self.types.insert(class_name.clone(), object);
                self.classes.insert(
                    class_name.clone(),
                    ClassDef {
                        parent,
                        fields,
                        methods,
                    },
                );
                return Ok(());
            }

            let (visibility, member) = if source.to_ascii_uppercase().starts_with("PRIVATE ") {
                (Visibility::Private, source[8..].trim())
            } else if source.to_ascii_uppercase().starts_with("PUBLIC ") {
                (Visibility::Public, source[7..].trim())
            } else {
                (Visibility::Public, source.as_ref())
            };
            let upper_member = member.to_ascii_uppercase();
            if upper_member.starts_with("PROCEDURE ") || upper_member.starts_with("FUNCTION ") {
                let routine = self.routine(member_line, member)?;
                let key = normalize(&routine.name);
                if methods.contains_key(&key) {
                    return Err(diag(
                        member_line,
                        1,
                        format!("method `{}` is already defined in `{name}`", routine.name),
                    ));
                }
                methods.insert(
                    key,
                    ClassMethod {
                        routine,
                        owner: class_name.clone(),
                        visibility,
                    },
                );
                continue;
            }

            self.at += 1;
            let field_source = member.strip_prefix("DECLARE ").unwrap_or(member).trim();
            let (field_name, value) = parse_declaration(field_source, member_line, &self.types)?;
            if fields.iter().any(|field| field.name == field_name) {
                return Err(diag(
                    member_line,
                    1,
                    format!("field `{field_name}` is already declared in `{name}` or its parent"),
                ));
            }
            fields.push(ClassField {
                name: field_name,
                owner: class_name.clone(),
                visibility,
                value,
            });
        }
        Err(diag(line, 1, "class is missing ENDCLASS"))
    }

    fn define(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let Some((name_and_values, type_name)) = source.split_once(':') else {
            return Err(diag(line, 8, "expected `DEFINE Name (values) : SetType`"));
        };
        let open = name_and_values
            .find('(')
            .ok_or_else(|| diag(line, 8, "DEFINE requires a parenthesized value list"))?;
        let close = name_and_values
            .rfind(')')
            .filter(|close| *close > open)
            .ok_or_else(|| diag(line, open + 9, "expected `)` after set values"))?;
        if !name_and_values[close + 1..].trim().is_empty() {
            return Err(diag(line, close + 9, "unexpected text after set values"));
        }
        let name = name_and_values[..open].trim();
        if !valid_identifier(name) {
            return Err(diag(line, 8, "invalid set name"));
        }
        let key = normalize(name);
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 8, format!("`{name}` is already declared")));
        }
        let type_name = normalize(type_name.trim());
        let Some(Value::Set {
            type_name: set_type,
            element_type,
            ..
        }) = self.types.get(&type_name).cloned()
        else {
            return Err(diag(line, 8, format!("`{type_name}` is not a set type")));
        };
        let mut values = Vec::new();
        for item in split_commas(&name_and_values[open + 1..close]) {
            let expression = ExprParser::parse(item.trim(), line)?;
            let value = match expression {
                Expr::Integer(n) => Value::Integer(n),
                Expr::Real(n) => Value::Real(n),
                Expr::Character(c) => Value::Character(c),
                Expr::String(s) => Value::String(s),
                Expr::Boolean(b) => Value::Boolean(b),
                Expr::Variable(member) => self
                    .constants
                    .get(&normalize(&member))
                    .cloned()
                    .ok_or_else(|| diag(line, 8, format!("unknown set member `{member}`")))?,
                _ => {
                    return Err(diag(
                        line,
                        8,
                        "set values must be literals or defined values",
                    ));
                }
            };
            let value = assign_target_type(&element_type, value).map_err(|error| {
                diag(
                    line,
                    8,
                    format!("set value has the wrong type: {}", error.message),
                )
            })?;
            if !values.contains(&value) {
                values.push(value);
            }
        }
        if values.is_empty() {
            return Err(diag(
                line,
                8,
                "set definition must include at least one value",
            ));
        }
        self.constants.insert(
            key,
            Value::Set {
                type_name: set_type,
                element_type,
                values,
            },
        );
        self.at += 1;
        Ok(())
    }

    fn constant(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let (key, value) = parse_constant_declaration(source, line)?;
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 10, format!("`{key}` is already declared")));
        }
        self.constants.insert(key, value);
        Ok(())
    }

    fn routine(&mut self, line: usize, header: &str) -> Result<Routine, Diagnostic> {
        let upper = header.to_ascii_uppercase();
        let is_function = upper.starts_with("FUNCTION ");
        let start = if is_function { 9 } else { 10 };
        let open = header
            .find('(')
            .ok_or_else(|| diag(line, start, "routine parameters must use parentheses"))?;
        let close = header[open + 1..]
            .find(')')
            .map(|n| n + open + 1)
            .ok_or_else(|| diag(line, open + 1, "expected `)`"))?;
        let name = header[start..open].trim().to_owned();
        if !valid_identifier(&name) {
            return Err(diag(line, start, "invalid routine name"));
        }
        let mut parameters = Vec::new();
        let mut by_reference = false;
        for parameter in split_commas(&header[open + 1..close]) {
            if parameter.trim().is_empty() {
                continue;
            }
            let mut declaration = parameter.trim();
            let upper_declaration = declaration.to_ascii_uppercase();
            if upper_declaration.starts_with("BYREF ") {
                by_reference = true;
                declaration = declaration[6..].trim_start();
            } else if upper_declaration.starts_with("BYVAL ") {
                by_reference = false;
                declaration = declaration[6..].trim_start();
            }
            let Some((param, ty)) = declaration.split_once(':') else {
                return Err(diag(line, open + 1, "expected `parameter : type`"));
            };
            let param = param.trim().to_owned();
            if !valid_identifier(&param) {
                return Err(diag(line, open + 1, "invalid parameter name"));
            }
            parameters.push(RoutineParameter {
                name: param,
                type_name: ty.trim().to_owned(),
                by_reference,
            });
        }
        if is_function && parameters.iter().any(|parameter| parameter.by_reference) {
            return Err(diag(
                line,
                open + 1,
                "Cambridge pseudocode functions cannot have BYREF parameters",
            ));
        }
        let return_type = if is_function {
            let rest = header[close + 1..].trim();
            let upper_rest = rest.to_ascii_uppercase();
            let position = upper_rest
                .find("RETURNS")
                .ok_or_else(|| diag(line, close + 2, "function header requires RETURNS"))?;
            Some(rest[position + 7..].trim().to_owned())
        } else {
            None
        };
        let end = if is_function {
            "ENDFUNCTION"
        } else {
            "ENDPROCEDURE"
        };
        self.at += 1;
        self.routine_body_depth += 1;
        let body = self.block_until(&[end])?;
        self.routine_body_depth -= 1;
        if self.at >= self.lines.len() || !eq(&self.lines[self.at].1, end) {
            return Err(diag(line, 1, format!("routine is missing {end}")));
        }
        self.at += 1;
        Ok(Routine {
            name,
            parameters,
            return_type,
            body,
            line,
        })
    }

    fn block_until(&mut self, terminators: &[&str]) -> Result<Vec<Stmt>, Diagnostic> {
        let mut body = Vec::new();
        while self.at < self.lines.len() {
            let (line, source) = self.lines[self.at].clone();
            if terminators.iter().any(|end| is_terminator(&source, end)) {
                break;
            }
            self.at += 1;
            let upper = source.to_ascii_uppercase();
            if upper.starts_with("DECLARE ") {
                let (name, value) = parse_declaration(&source[8..], line, &self.types)?;
                body.push(Stmt::Declare(name, value));
            } else if upper.starts_with("CONSTANT ") {
                if self.routine_body_depth == 0 {
                    return Err(diag(
                        line,
                        1,
                        "CONSTANT inside a control block must be declared in a routine",
                    ));
                }
                body.push(
                    parse_constant_declaration(&source[9..], line)
                        .map(|(name, value)| Stmt::Constant(name, value))?,
                );
            } else {
                body.push(self.statement(line, &source)?);
            }
        }
        Ok(body)
    }

    fn statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        if starts_with_ascii_case(source, "IF ") {
            let then = find_ascii_case(source, " THEN")
                .ok_or_else(|| diag(line, 1, "IF requires THEN"))?;
            let condition = ExprParser::parse(source[3..then].trim(), line)?;
            let yes = self.block_until(&["ELSE", "ENDIF"])?;
            let no = if self.at < self.lines.len() && eq(&self.lines[self.at].1, "ELSE") {
                self.at += 1;
                self.block_until(&["ENDIF"])?
            } else {
                Vec::new()
            };
            if self.at >= self.lines.len() || !eq(&self.lines[self.at].1, "ENDIF") {
                return Err(diag(line, 1, "IF is missing ENDIF"));
            }
            self.at += 1;
            return Ok(Stmt::If(condition, yes, no));
        }
        if starts_with_ascii_case(source, "CASE OF ") {
            let selector = ExprParser::parse(source[8..].trim(), line)?;
            let mut arms = Vec::new();
            let mut otherwise_seen = false;
            while self.at < self.lines.len() {
                let (arm_line, text) = self.lines[self.at].clone();
                if eq(&text, "ENDCASE") {
                    self.at += 1;
                    return Ok(Stmt::Case(selector, arms));
                }
                let Some(colon) = case_colon(&text) else {
                    return Err(diag(
                        arm_line,
                        1,
                        "CASE branch requires a label followed by `:`",
                    ));
                };
                let label = text[..colon].trim();
                if otherwise_seen {
                    return Err(diag(arm_line, 1, "OTHERWISE must be the final CASE branch"));
                }
                let (lower, upper_bound) = if eq(label, "OTHERWISE") {
                    otherwise_seen = true;
                    (None, None)
                } else if let Some(range) = find_word(label, "TO") {
                    (
                        Some(ExprParser::parse(label[..range].trim(), arm_line)?),
                        Some(ExprParser::parse(label[range + 2..].trim(), arm_line)?),
                    )
                } else {
                    (Some(ExprParser::parse(label, arm_line)?), None)
                };
                self.at += 1;
                let mut statements = Vec::new();
                let inline = text[colon + 1..].trim();
                if !inline.is_empty() {
                    statements.push(self.statement(arm_line, inline)?);
                }
                while self.at < self.lines.len() {
                    let (next_line, next) = self.lines[self.at].clone();
                    if eq(&next, "ENDCASE") || case_colon(&next).is_some() {
                        break;
                    }
                    self.at += 1;
                    statements.push(self.statement(next_line, &next)?);
                }
                arms.push(CaseArm {
                    lower,
                    upper: upper_bound,
                    body: statements,
                });
            }
            return Err(diag(line, 1, "CASE is missing ENDCASE"));
        }
        if starts_with_ascii_case(source, "FOR ") {
            let body_text = &source[4..];
            let arrow = body_text.find('←').or_else(|| body_text.find("<-"));
            let Some(arrow) = arrow else {
                return Err(diag(line, 1, "FOR requires an assignment arrow"));
            };
            let name = body_text[..arrow].trim().to_owned();
            let arrow_width = if body_text[arrow..].starts_with('←') {
                '←'.len_utf8()
            } else {
                2
            };
            let rest = body_text[arrow + arrow_width..].trim();
            let upper_rest = rest.to_ascii_uppercase();
            let to = upper_rest
                .find(" TO ")
                .ok_or_else(|| diag(line, arrow + 1, "FOR requires TO"))?;
            let start = ExprParser::parse(rest[..to].trim(), line)?;
            let after_to = &rest[to + 4..];
            let step_pos = after_to.to_ascii_uppercase().find(" STEP ");
            let (end_text, step_text) = if let Some(pos) = step_pos {
                (&after_to[..pos], &after_to[pos + 6..])
            } else {
                (after_to, "1")
            };
            let end = ExprParser::parse(end_text.trim(), line)?;
            let step = ExprParser::parse(step_text.trim(), line)?;
            let body = self.block_until(&["NEXT"])?;
            if self.at >= self.lines.len()
                || !self.lines[self.at]
                    .1
                    .to_ascii_uppercase()
                    .starts_with("NEXT")
            {
                return Err(diag(line, 1, "FOR is missing NEXT"));
            }
            let next_identifier = self.lines[self.at].1[4..].trim();
            if !next_identifier.is_empty() && !eq(next_identifier, &name) {
                return Err(diag(
                    self.lines[self.at].0,
                    5,
                    "NEXT identifier does not match FOR counter",
                ));
            }
            self.at += 1;
            return Ok(Stmt::For(name, start, end, step, body));
        }
        if starts_with_ascii_case(source, "WHILE ") {
            let condition_end = find_ascii_case(source, " DO").unwrap_or(source.len());
            let condition = ExprParser::parse(source[6..condition_end].trim(), line)?;
            let body = self.block_until(&["ENDWHILE"])?;
            if self.at >= self.lines.len() {
                return Err(diag(line, 1, "WHILE is missing ENDWHILE"));
            }
            self.at += 1;
            return Ok(Stmt::While(condition, body));
        }
        if eq(source, "REPEAT") {
            let body = self.block_until(&["UNTIL"])?;
            if self.at >= self.lines.len() {
                return Err(diag(line, 1, "REPEAT is missing UNTIL"));
            }
            let condition_line = self.lines[self.at].0;
            let condition_text = self.lines[self.at].1[5..].trim();
            let condition = ExprParser::parse(condition_text, condition_line)?;
            self.at += 1;
            return Ok(Stmt::Repeat(body, condition));
        }
        if starts_with_ascii_case(source, "OPENFILE ") {
            let rest = source[9..].trim();
            let Some(for_at) = find_word(rest, "FOR") else {
                return Err(diag(line, 1, "OPENFILE requires FOR and a file mode"));
            };
            let path = ExprParser::parse(rest[..for_at].trim(), line)?;
            let mode = match rest[for_at + 3..].trim().to_ascii_uppercase().as_str() {
                "READ" => FileMode::Read,
                "WRITE" => FileMode::Write,
                "APPEND" => FileMode::Append,
                "RANDOM" => FileMode::Random,
                mode => return Err(diag(line, for_at + 4, format!("unknown file mode {mode}"))),
            };
            return Ok(Stmt::OpenFile(path, mode));
        }
        if starts_with_ascii_case(source, "READFILE ") {
            let parts = split_commas(&source[9..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "READFILE requires a file and destination variable",
                ));
            }
            return Ok(Stmt::ReadFile(
                ExprParser::parse(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "WRITEFILE ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "WRITEFILE requires a file and one line of data",
                ));
            }
            return Ok(Stmt::WriteFile(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "CLOSEFILE ") {
            return Ok(Stmt::CloseFile(ExprParser::parse(
                source[10..].trim(),
                line,
            )?));
        }
        if starts_with_ascii_case(source, "SEEK ") {
            let parts = split_commas(&source[5..]);
            if parts.len() != 2 {
                return Err(diag(line, 1, "SEEK requires a file and record address"));
            }
            return Ok(Stmt::Seek(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "GETRECORD ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "GETRECORD requires a file and destination variable",
                ));
            }
            return Ok(Stmt::GetRecord(
                ExprParser::parse(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "PUTRECORD ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(line, 1, "PUTRECORD requires a file and record value"));
            }
            return Ok(Stmt::PutRecord(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "INPUT ") {
            return Ok(Stmt::Input(parse_target(source[6..].trim(), line)?));
        }
        if starts_with_ascii_case(source, "OUTPUT ") {
            let expressions = split_commas(&source[7..])
                .into_iter()
                .map(|s| ExprParser::parse(s.trim(), line))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Stmt::Output(expressions));
        }
        if starts_with_ascii_case(source, "CALL ") {
            let (name, args) = call_parts(source[5..].trim(), line)?;
            return Ok(Stmt::Call(name, args));
        }
        if starts_with_ascii_case(source, "SUPER.") {
            let expression = ExprParser::parse(source, line)?;
            if let Expr::MethodCall(receiver, name, args) = expression {
                if matches!(*receiver, Expr::Variable(ref keyword) if eq(keyword, "SUPER")) {
                    return Ok(Stmt::SuperCall(name, args));
                }
            }
            return Err(diag(line, 1, "SUPER requires a parent-class method call"));
        }
        if source.eq_ignore_ascii_case("RETURN") || starts_with_ascii_case(source, "RETURN ") {
            let rest = source[6..].trim();
            return Ok(Stmt::Return(if rest.is_empty() {
                None
            } else {
                Some(ExprParser::parse(rest, line)?)
            }));
        }
        if let Some(position) = assignment_arrow(source) {
            let width = if source[position..].starts_with('←') {
                '←'.len_utf8()
            } else {
                2
            };
            let target = parse_target(source[..position].trim(), line)?;
            let value = ExprParser::parse(source[position + width..].trim(), line)?;
            return Ok(Stmt::Assign(target, value));
        }
        if let Ok(expression) = ExprParser::parse(source, line) {
            if matches!(expression, Expr::MethodCall(_, _, _)) {
                return Ok(Stmt::MethodCall(expression));
            }
        }
        Err(diag(line, 1, format!("unsupported statement `{source}`")))
    }
}

fn parse_declaration(
    source: &str,
    line: usize,
    types: &HashMap<String, Value>,
) -> Result<(String, Value), Diagnostic> {
    let Some((name, type_text)) = source.split_once(':') else {
        return Err(diag(line, 9, "expected `name : type`"));
    };
    let name = name.trim();
    if !valid_identifier(name) {
        return Err(diag(line, 9, "invalid identifier"));
    }
    let value = default_value(type_text.trim(), types).ok_or_else(|| {
        diag(
            line,
            9,
            format!("unsupported data type `{}`", type_text.trim()),
        )
    })?;
    Ok((normalize(name), value))
}

fn parse_constant_declaration(source: &str, line: usize) -> Result<(String, Value), Diagnostic> {
    let Some((name, literal)) = source.split_once('=') else {
        return Err(diag(line, 10, "expected `CONSTANT name = literal`"));
    };
    let name = name.trim();
    if !valid_identifier(name) {
        return Err(diag(line, 10, "invalid constant identifier"));
    }
    let expression = ExprParser::parse(literal.trim(), line)?;
    let value = match expression {
        Expr::Integer(n) => Value::Integer(n),
        Expr::Real(n) => Value::Real(n),
        Expr::Character(c) => Value::Character(c),
        Expr::String(s) => Value::String(s),
        Expr::Boolean(b) => Value::Boolean(b),
        Expr::Date(date) => Value::Date(Some(date)),
        _ => return Err(diag(line, 10, "constants must use a literal value")),
    };
    Ok((normalize(name), value))
}

fn default_value(type_text: &str, types: &HashMap<String, Value>) -> Option<Value> {
    let ty = type_text.trim();
    let upper = ty.to_ascii_uppercase();
    match upper.as_str() {
        "INTEGER" => return Some(Value::Integer(0)),
        "REAL" => return Some(Value::Real(0.0)),
        "CHAR" => return Some(Value::Character('\0')),
        "STRING" => return Some(Value::String(String::new())),
        "BOOLEAN" => return Some(Value::Boolean(false)),
        "DATE" => return Some(Value::Date(None)),
        _ => {}
    }
    if let Some(value) = types.get(&normalize(ty)) {
        return Some(value.clone());
    }
    if !upper.starts_with("ARRAY[") {
        return None;
    }
    let close = ty.find(']')?;
    let mut bounds = Vec::new();
    for dimension in split_commas(&ty[6..close]) {
        let (lower, upper) = dimension.split_once(':')?;
        let lower: i64 = lower.trim().parse().ok()?;
        let upper: i64 = upper.trim().parse().ok()?;
        if upper < lower {
            return None;
        }
        bounds.push((lower, upper));
    }
    if bounds.is_empty() {
        return None;
    }
    let rest = ty[close + 1..].trim();
    let upper_rest = rest.to_ascii_uppercase();
    let of = upper_rest.strip_prefix("OF ")?;
    let element = default_value(of.trim(), types)?;
    let mut count = 1_usize;
    for (low, high) in &bounds {
        let width = *high as i128 - *low as i128 + 1;
        if !(1..=1_000_000).contains(&width) {
            return None;
        }
        count = count.checked_mul(width as usize)?;
        if count > 1_000_000 {
            return None;
        }
    }
    Some(Value::Array {
        bounds,
        values: vec![element; count],
    })
}

fn value_type_signature(value: &Value) -> String {
    match value {
        Value::Integer(_) => "INTEGER".into(),
        Value::Real(_) => "REAL".into(),
        Value::Character(_) => "CHAR".into(),
        Value::String(_) => "STRING".into(),
        Value::Boolean(_) => "BOOLEAN".into(),
        Value::Date(_) => "DATE".into(),
        Value::Enumeration { type_name, .. } => format!("ENUM:{type_name}"),
        Value::Array { bounds, values } => {
            let element = values.first().map(value_type_signature).unwrap_or_default();
            format!("ARRAY:{bounds:?}:{element}")
        }
        Value::Record { type_name, .. } => format!("RECORD:{type_name}"),
        Value::Object { class_name, .. } => format!("OBJECT:{class_name}"),
        Value::Set { type_name, .. } => format!("SET:{type_name}"),
        Value::Pointer { target_type, .. } => format!("POINTER:{target_type}"),
    }
}

fn valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_commas(source: &str) -> Vec<&str> {
    if !source.contains(',') {
        return vec![source];
    }
    let mut result = Vec::new();
    let (mut start, mut depth, mut quote) = (0, 0_i32, None);
    let mut chars = source.char_indices().peekable();
    while let Some((byte, c)) = chars.next() {
        if c == '"' || c == '\'' {
            if quote == Some(c) && chars.peek().is_some_and(|(_, next)| *next == c) {
                chars.next();
                continue;
            }
            quote = if quote == Some(c) {
                None
            } else if quote.is_none() {
                Some(c)
            } else {
                quote
            };
        } else if quote.is_none() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                ',' if depth == 0 => {
                    result.push(&source[start..byte]);
                    start = byte + 1;
                }
                _ => {}
            }
        }
    }
    result.push(&source[start..]);
    result
}

fn case_colon(source: &str) -> Option<usize> {
    let (mut depth, mut quote) = (0_i32, None);
    for (index, character) in source.char_indices() {
        if character == '"' || character == '\'' || character == 'ꞌ' {
            quote = if quote == Some(character) {
                None
            } else if quote.is_none() {
                Some(character)
            } else {
                quote
            };
        } else if quote.is_none() {
            match character {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                ':' if depth == 0 => return Some(index),
                _ => {}
            }
        }
    }
    None
}

fn find_word(source: &str, word: &str) -> Option<usize> {
    let mut quote = None;
    let mut chars = source.char_indices().peekable();
    while let Some((byte, character)) = chars.next() {
        if matches!(character, '"' | '\'' | 'ꞌ') {
            if quote == Some(character)
                && chars.peek().is_some_and(|(_, next)| *next == character)
            {
                chars.next();
                continue;
            }
            quote = if quote == Some(character) {
                None
            } else if quote.is_none() {
                Some(character)
            } else {
                quote
            };
        } else if quote.is_none() && starts_with_word(source, byte, word) {
            return Some(byte + 1);
        }
    }
    None
}

fn starts_with_word(source: &str, byte: usize, word: &str) -> bool {
    let Some(rest) = source.get(byte..) else {
        return false;
    };
    if !rest.starts_with(' ') {
        return false;
    }
    let word_end = 1 + word.len();
    rest.get(1..word_end)
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(word))
        && rest.as_bytes().get(word_end) == Some(&b' ')
}

fn assignment_arrow(source: &str) -> Option<usize> {
    let (mut depth, mut quote) = (0_i32, None);
    let mut chars = source.char_indices().peekable();
    while let Some((byte, c)) = chars.next() {
        if c == '"' || c == '\'' {
            quote = if quote == Some(c) {
                None
            } else if quote.is_none() {
                Some(c)
            } else {
                quote
            };
        } else if quote.is_none() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '←' if depth == 0 => return Some(byte),
                '<' if depth == 0 && chars.peek().is_some_and(|(_, next)| *next == '-') => {
                    return Some(byte);
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_target(source: &str, line: usize) -> Result<Target, Diagnostic> {
    let expression = ExprParser::parse(source.trim(), line)?;
    expression_target(&expression).map_err(|_| diag(line, 1, "invalid assignment target"))
}

fn call_parts(source: &str, line: usize) -> Result<(String, Vec<Expr>), Diagnostic> {
    let open = source
        .find('(')
        .ok_or_else(|| diag(line, 1, "CALL requires parentheses"))?;
    let close = source
        .rfind(')')
        .ok_or_else(|| diag(line, open + 1, "expected `)`"))?;
    if !source[close + 1..].trim().is_empty() {
        return Err(diag(line, close + 2, "unexpected text after call"));
    }
    let name = source[..open].trim();
    if !valid_identifier(name) {
        return Err(diag(line, 1, "invalid routine name"));
    }
    let args = split_commas(&source[open + 1..close])
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| ExprParser::parse(s.trim(), line))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((normalize(name), args))
}
