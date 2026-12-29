use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
    Cambridge2026,
    Cambridge2027To2029,
}

impl Edition {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cambridge2026 => "2026",
            Self::Cambridge2027To2029 => "2027-2029",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            self.span.line, self.span.column, self.message
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CalendarDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl CalendarDate {
    pub(super) fn new(day: u8, month: u8, year: u16) -> Option<Self> {
        if year == 0 {
            return None;
        }
        let days_in_month = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year % 400 == 0 || year % 4 == 0 && year % 100 != 0 => 29,
            2 => 28,
            _ => return None,
        };
        (day > 0 && day <= days_in_month).then_some(Self { year, month, day })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Integer(i64),
    Real(f64),
    Character(char),
    String(String),
    Boolean(bool),
    Date(Option<CalendarDate>),
    Enumeration {
        type_name: String,
        member: String,
        ordinal: usize,
        members: Vec<String>,
    },
    Array {
        bounds: Vec<(i64, i64)>,
        values: Vec<Value>,
    },
    Record {
        type_name: String,
        fields: Vec<(String, Value)>,
    },
    Object {
        class_name: String,
        fields: Vec<(String, Value)>,
    },
    Set {
        type_name: String,
        element_type: Box<Value>,
        values: Vec<Value>,
    },
    Pointer {
        type_name: String,
        target_type: String,
        address: Option<u64>,
    },
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(n) => write!(f, "{n}"),
            Self::Real(n) => write!(f, "{n}"),
            Self::Character(c) => write!(f, "{c}"),
            Self::String(s) => f.write_str(s),
            Self::Boolean(b) => write!(f, "{}", if *b { "TRUE" } else { "FALSE" }),
            Self::Date(Some(date)) => {
                write!(f, "{:02}/{:02}/{:04}", date.day, date.month, date.year)
            }
            Self::Date(None) => Ok(()),
            Self::Enumeration { member, .. } => f.write_str(member),
            Self::Array { values, .. } => {
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{value}")?;
                }
                Ok(())
            }
            Self::Record { fields, .. } => {
                for (i, (_, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{value}")?;
                }
                Ok(())
            }
            Self::Object { class_name, .. } => write!(f, "<{class_name} object>"),
            Self::Set { values, .. } => {
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{value}")?;
                }
                Ok(())
            }
            Self::Pointer { address, .. } => match address {
                Some(_) => f.write_str("<pointer>"),
                None => f.write_str("NULL"),
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub edition: Edition,
    pub(super) variables: HashMap<String, Value>,
    pub(super) constants: HashMap<String, Value>,
    pub(super) types: HashMap<String, Value>,
    pub(super) routines: HashMap<String, Routine>,
    pub(super) classes: HashMap<String, ClassDef>,
    pub(super) body: Vec<Stmt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visibility {
    Public,
    Private,
}

#[derive(Clone, Debug)]
pub(super) struct ClassField {
    pub(super) name: String,
    pub(super) owner: String,
    pub(super) visibility: Visibility,
    pub(super) value: Value,
}

#[derive(Clone, Debug)]
pub(super) struct ClassMethod {
    pub(super) routine: Routine,
    pub(super) owner: String,
    pub(super) visibility: Visibility,
}

#[derive(Clone, Debug)]
pub(super) struct ClassDef {
    pub(super) parent: Option<String>,
    pub(super) fields: Vec<ClassField>,
    pub(super) methods: HashMap<String, ClassMethod>,
}

#[derive(Clone, Debug)]
pub(super) struct Routine {
    pub(super) name: String,
    pub(super) parameters: Vec<RoutineParameter>,
    pub(super) return_type: Option<String>,
    pub(super) body: Vec<Stmt>,
    pub(super) line: usize,
}

#[derive(Clone, Debug)]
pub(super) struct RoutineParameter {
    pub(super) name: String,
    pub(super) type_name: String,
    pub(super) by_reference: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Stmt {
    Located(usize, Box<Stmt>),
    Declare(String, Value),
    Constant(String, Value),
    Assign(Target, Expr),
    Input(Target),
    Output(Vec<Expr>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    Case(Expr, Vec<CaseArm>),
    For(String, Expr, Expr, Expr, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Repeat(Vec<Stmt>, Expr),
    Call(String, Vec<Expr>),
    MethodCall(Expr),
    SuperCall(String, Vec<Expr>),
    Return(Option<Expr>),
    OpenFile(Expr, FileMode),
    ReadFile(Expr, Target),
    WriteFile(Expr, Expr),
    CloseFile(Expr),
    Seek(Expr, Expr),
    GetRecord(Expr, Target),
    PutRecord(Expr, Expr),
}

impl Stmt {
    pub(super) fn located(self, line: usize) -> Self {
        Self::Located(line, Box::new(self))
    }

    pub(super) fn inner(&self) -> &Self {
        match self {
            Self::Located(_, statement) => statement.inner(),
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    Read,
    Write,
    Append,
    Random,
}

#[derive(Clone, Debug)]
pub(super) struct CaseArm {
    pub(super) lower: Option<Expr>,
    pub(super) upper: Option<Expr>,
    pub(super) body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Variable(String),
    Index(String, Vec<Expr>),
    // Frozen storage bypasses name lookup in subsequent call frames.
    Storage(String),
    StorageIndex(String, Vec<Expr>),
    Field(Box<Target>, String),
    NestedIndex(Box<Target>, Vec<Expr>),
    Dereference(Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Expr {
    Integer(i64),
    Real(f64),
    Character(char),
    String(String),
    Boolean(bool),
    Date(CalendarDate),
    Variable(String),
    Index(String, Vec<Expr>),
    Field(Box<Expr>, String),
    NestedIndex(Box<Expr>, Vec<Expr>),
    AddressOf(Box<Expr>),
    Dereference(Box<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Box<Expr>, Op, Box<Expr>),
    Call(String, Vec<Expr>),
    MethodCall(Box<Expr>, String, Vec<Expr>),
    New(String, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unary {
    Negate,
    Not,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Add,
    Sub,
    Mul,
    Div,
    IntDiv,
    Mod,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tk {
    Integer(i64),
    Real(f64),
    Character(char),
    String(String),
    Date(CalendarDate),
    Name(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Dot,
    Comma,
    Colon,
    Plus,
    Minus,
    Star,
    Caret,
    Slash,
    Ampersand,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Arrow,
    Eof,
}
#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: Tk,
    pub(super) column: usize,
}
