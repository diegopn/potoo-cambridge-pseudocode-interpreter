use super::*;

/// Constructs recognized by the Cambridge parser for source inspection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorConstruct {
    Function,
    Procedure,
    Declaration,
    Assignment,
    Call,
    MethodCall,
    Input,
    Output,
    Decision,
    Loop,
    Return,
    Other,
}

/// A declaration or parameter as written in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorSymbol {
    pub name: String,
    pub type_name: String,
    pub is_constant: bool,
    pub by_reference: bool,
    pub initializer: Option<String>,
}

/// Information available from one physical source line, including incomplete lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorLine {
    pub construct: EditorConstruct,
    pub name: Option<String>,
    pub return_type: Option<String>,
    pub parameters: Vec<EditorSymbol>,
    pub variables: Vec<EditorSymbol>,
    pub identifier: Option<String>,
    pub call: Option<EditorCall>,
}

impl EditorLine {
    fn new(construct: EditorConstruct, name: Option<String>) -> Self {
        Self {
            construct,
            name,
            return_type: None,
            parameters: Vec::new(),
            variables: Vec::new(),
            identifier: None,
            call: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DefinitionHead {
    Declare,
    Constant,
    Type,
    Class,
    Define,
    Procedure,
    Function,
}

pub(super) fn definition_head(source: &str, partial: bool) -> Option<DefinitionHead> {
    use DefinitionHead::*;
    const HEADS: &[(&str, DefinitionHead)] = &[
        ("DECLARE ", Declare),
        ("CONSTANT ", Constant),
        ("TYPE ", Type),
        ("CLASS ", Class),
        ("DEFINE ", Define),
        ("PROCEDURE ", Procedure),
        ("FUNCTION ", Function),
    ];
    HEADS.iter().find_map(|&(prefix, head)| {
        let word = prefix.trim_end();
        let matches = if partial {
            source
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .is_some_and(|first| eq(first, word))
        } else {
            starts_with_ascii_case(source, prefix)
        };
        matches.then_some(head)
    })
}

fn after_word(source: &str) -> &str {
    source
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim_start())
}

fn target_name(target: &Target) -> Option<&str> {
    match target {
        Target::Variable(name)
        | Target::Index(name, _)
        | Target::Storage(name)
        | Target::StorageIndex(name, _) => Some(name),
        Target::Field(base, _) | Target::NestedIndex(base, _) => target_name(base),
        Target::Dereference(_) => None,
    }
}

fn routine_line(source: &str, is_function: bool) -> EditorLine {
    let construct = if is_function {
        EditorConstruct::Function
    } else {
        EditorConstruct::Procedure
    };
    let rest = after_word(source);
    let name = rest.split('(').next().unwrap_or_default().trim();
    let name = valid_identifier(name).then(|| name.to_owned());
    let mut result = EditorLine::new(construct, name.clone());
    result.identifier = name;
    if result.name.is_none() || !rest.contains('(') {
        return result;
    }

    // Parse a partial header with the same parser used for execution. Any
    // inserted return type is discarded from the editor view.
    let mut header = source.to_owned();
    if !header.contains(')') {
        header.push(')');
    }
    let synthetic_result = is_function && !header.to_ascii_uppercase().contains("RETURNS");
    if synthetic_result {
        header.push_str(" RETURNS INTEGER");
    }
    let mut parser = Parser {
        raw_lines: vec![&header],
        lines: Vec::new(),
        at: 0,
        routine_body_depth: 0,
        statement_depth: 0,
        stack_bounds: stack::current_stack_bounds(),
        variables: HashMap::new(),
        constants: HashMap::new(),
        types: HashMap::new(),
        routines: HashMap::new(),
        classes: HashMap::new(),
    };
    if let Ok((name, parameters, return_type)) = parser.routine_header(1, &header) {
        result.name = Some(name);
        result.parameters = parameters
            .into_iter()
            .map(|p| EditorSymbol {
                name: p.name,
                type_name: p.type_name,
                by_reference: p.by_reference,
                is_constant: false,
                initializer: None,
            })
            .collect();
        if !synthetic_result {
            result.return_type = return_type;
        }
    }
    result
}

/// Inspects a physical line using the parser's declaration, header and statement rules.
/// Incomplete expressions do not prevent inspection of a recognized statement head.
pub fn inspect_line(source: &str) -> Option<EditorLine> {
    let mut line = inspect_line_inner(source)?;
    if matches!(
        line.construct,
        EditorConstruct::Call | EditorConstruct::MethodCall | EditorConstruct::Input
    ) {
        line.call = inspect_call(source);
    }
    Some(line)
}

fn inspect_line_inner(source: &str) -> Option<EditorLine> {
    let source = trim_source_line(strip_comment(source));
    if source.is_empty() {
        return None;
    }
    let (_, member) = class_member(source);
    if let Some(head) = definition_head(member, true) {
        use DefinitionHead::*;
        match head {
            Declare | Constant => {
                let mut result = EditorLine::new(
                    EditorConstruct::Declaration,
                    member
                        .split_whitespace()
                        .next()
                        .map(str::to_ascii_lowercase),
                );
                let rest = after_word(member);
                if head == Declare {
                    if let Some((name, ty)) = declaration_parts(rest) {
                        result.identifier = Some(name.to_owned());
                        result.variables.push(EditorSymbol {
                            name: name.to_owned(),
                            type_name: ty.to_owned(),
                            is_constant: false,
                            by_reference: false,
                            initializer: None,
                        });
                    }
                } else if let Some((name, value)) = rest.split_once('=')
                    && valid_identifier(name.trim())
                {
                    let name = name.trim().to_owned();
                    result.identifier = Some(name.clone());
                    result.variables.push(EditorSymbol {
                        name,
                        type_name: "?".into(),
                        is_constant: true,
                        by_reference: false,
                        initializer: Some(value.trim().to_owned()),
                    });
                }
                return Some(result);
            }
            Procedure | Function => return Some(routine_line(member, head == Function)),
            Type | Class | Define => {
                return Some(EditorLine::new(
                    EditorConstruct::Other,
                    member
                        .split_whitespace()
                        .next()
                        .map(str::to_ascii_lowercase),
                ));
            }
        }
    }
    if member != source
        && let Some((name, ty)) = declaration_parts(member)
    {
        let mut result = EditorLine::new(EditorConstruct::Declaration, Some(name.to_owned()));
        result.identifier = Some(name.to_owned());
        result.variables.push(EditorSymbol {
            name: name.to_owned(),
            type_name: ty.to_owned(),
            is_constant: false,
            by_reference: false,
            initializer: None,
        });
        return Some(result);
    }
    if let Some(head) = statement_head(member, true) {
        use StatementHead::*;
        let construct = match head {
            If | Case => EditorConstruct::Decision,
            For | While | Repeat => EditorConstruct::Loop,
            Input => EditorConstruct::Input,
            Output => EditorConstruct::Output,
            Call | Super => EditorConstruct::Call,
            Return => EditorConstruct::Return,
            OpenFile | ReadFile | WriteFile | CloseFile | Seek | GetRecord | PutRecord => {
                EditorConstruct::Other
            }
        };
        return Some(EditorLine::new(
            construct,
            member
                .split_whitespace()
                .next()
                .map(str::to_ascii_lowercase),
        ));
    }
    if let Some(position) = assignment_arrow(member) {
        let target = member[..position].trim();
        let parsed = parse_target(target, 1, member).ok()?;
        let mut result = EditorLine::new(EditorConstruct::Assignment, Some(target.to_owned()));
        result.identifier = target_name(&parsed).map(|name| {
            target
                .get(..name.len())
                .filter(|prefix| prefix.eq_ignore_ascii_case(name))
                .unwrap_or(name)
                .to_owned()
        });
        return Some(result);
    }
    if inspect_call(source).is_some_and(|call| call.receiver.is_some()) {
        return Some(EditorLine::new(EditorConstruct::MethodCall, None));
    }
    None
}

/// Returns identifiers in source order, including those in incomplete lines.
pub fn editor_identifiers(source: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    source
        .lines()
        .filter_map(inspect_line)
        .filter_map(|line| line.identifier)
        .filter(|name| seen.insert(normalize(name)))
        .collect()
}

/// A call or input statement, with arguments kept in their original spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorCall {
    pub receiver: Option<String>,
    pub member: String,
    pub arguments: Vec<String>,
}

/// Inspects a physical call or input statement, including an unfinished call.
pub fn inspect_call(source: &str) -> Option<EditorCall> {
    let source = trim_source_line(strip_comment(source));
    let head = statement_head(source, true);
    if head == Some(StatementHead::Input) {
        let target = after_word(source);
        return Some(EditorCall {
            receiver: None,
            member: "input".to_owned(),
            arguments: (!target.is_empty())
                .then(|| target.to_owned())
                .into_iter()
                .collect(),
        });
    }

    let (receiver, callee, arguments) = if head == Some(StatementHead::Call) {
        let rest = after_word(source);
        let Some(open) = rest.find('(') else {
            return valid_identifier(rest).then(|| EditorCall {
                receiver: None,
                member: rest.to_owned(),
                arguments: Vec::new(),
            });
        };
        let callee = rest[..open].trim();
        if !valid_identifier(callee) {
            return None;
        }
        // The execution parser validates complete calls and uses split_commas.
        let complete = call_parts(rest, 1, rest).is_ok();
        let end = if complete {
            rest.rfind(')')?
        } else {
            rest.len()
        };
        (None, callee, &rest[open + 1..end])
    } else {
        let open = source.find('(')?;
        let path = source[..open].trim();
        let (receiver, member) = path.rsplit_once('.')?;
        if !valid_identifier(member) || parse_expression(receiver, 1, receiver).is_err() {
            return None;
        }
        let complete = match parse_expression(source, 1, source) {
            Ok(Expr::MethodCall(..)) => true,
            Ok(_) => return None,
            Err(_) => false,
        };
        let end = if complete {
            source.rfind(')')?
        } else {
            source.len()
        };
        (Some(receiver.to_owned()), member, &source[open + 1..end])
    };
    Some(EditorCall {
        receiver,
        member: callee.to_owned(),
        arguments: split_commas(arguments)
            .into_iter()
            .map(str::trim)
            .filter(|argument| !argument.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}
