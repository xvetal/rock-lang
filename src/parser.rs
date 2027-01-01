use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::{fmt, mem};

use crate::ast::{
    Access, Arm, BUILTIN_TYPES, BinaryOp, Block, Bound, Condition, ConstDecl, EnumDecl, Expr,
    ExprKind, Field, FnDecl, ImplDecl, LogicalOp, MAP, PART, Param, Pattern, PatternKind, Program,
    Signature, Stmt, StructDecl, Target, TestDecl, TraitDecl, Type, UnaryOp, Variant, has_method,
    is_builtin_trait, is_call, part_of, qualified_name, written,
};
use crate::lexer::{Located, MAX_DEPTH, NOT_A_FORMAT, Piece, Pos, Token};
use crate::prelude::{OPTION, RESULT, long_name};

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub pos: Pos,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, self.kind)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseErrorKind {
    Expected { what: &'static str, found: Token },
    Unexpected(Token),
    IntegerTooLarge,
    FloatPattern,
    EmptyRange,
    DuplicateTypeParam(String),
    ReturnOutsideFn,
    TryOutsideFn,
    SelfOutsideMethod,
    SelfTypeOutsideImpl,
    SelfInTrait,
    // `impl int` without a trait.
    BuiltinImpl(String),
    // A type that no trait can be implemented for, such as a tuple.
    ImplFor(Type),
    MisplacedRef,
    LateUse,
    CodeInModule,
    // A name that a module does not declare.
    NotInModule { name: String, module: String },
    // One that it declares without `pub`.
    PrivateInModule { name: String, module: String },
    MisplacedPub,
    PubInBlock,
    PubInTrait,
    ConstInBlock,
    TestInBlock,
    OrWithLet,
    // A variable with the name of a constant.
    IsConstant(String),
    // What comes after the colon in `{x:abc}` in a string.
    NotAFormat,
    // `geo` in `geo::Point` without `use geo;`.
    UnknownModule(String),
    // A name in `use` that the file already has, or a function or a variable
    // with the name of a built-in variant, such as `None`.
    AlreadyDeclared(String),
    BreakOutsideLoop,
    ContinueOutsideLoop,
    TooDeep,
}

impl ParseErrorKind {
    fn at(self, pos: Pos) -> ParseError {
        ParseError { kind: self, pos }
    }
}

impl fmt::Display for ParseErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ParseErrorKind::Expected {
                what,
                found: Token::Eof,
            } => {
                write!(f, "expected {what}, found end of input")
            }
            ParseErrorKind::Expected { what, found } => {
                write!(f, "expected {what}, found '{found}'")
            }
            ParseErrorKind::Unexpected(token) => write!(f, "unexpected '{token}'"),
            ParseErrorKind::IntegerTooLarge => write!(f, "integer literal is too large"),
            ParseErrorKind::FloatPattern => write!(f, "a float cannot be a pattern"),
            ParseErrorKind::EmptyRange => write!(f, "range pattern matches no value"),
            ParseErrorKind::DuplicateTypeParam(name) => {
                write!(f, "type parameter {name} is declared twice")
            }
            ParseErrorKind::ReturnOutsideFn => write!(f, "'return' outside of a function"),
            ParseErrorKind::TryOutsideFn => write!(f, "'?' outside of a function"),
            ParseErrorKind::SelfOutsideMethod => write!(f, "'self' outside of a method"),
            ParseErrorKind::SelfTypeOutsideImpl => write!(f, "'Self' outside of an impl block"),
            ParseErrorKind::SelfInTrait => write!(f, "'Self' in a trait can only be a type"),
            ParseErrorKind::BuiltinImpl(name) => write!(
                f,
                "{name} is a built-in type, only a trait can be implemented for it"
            ),
            ParseErrorKind::ImplFor(ty) => {
                write!(
                    f,
                    "cannot implement a trait for {}",
                    written(&ty.to_string())
                )
            }
            ParseErrorKind::MisplacedRef => {
                write!(
                    f,
                    "a reference can only be the type of a parameter, a variable, a struct field or what a function returns"
                )
            }
            ParseErrorKind::LateUse => write!(f, "'use' must come before other code"),
            ParseErrorKind::CodeInModule => {
                write!(f, "a module can only have declarations")
            }
            ParseErrorKind::NotInModule { name, module } => {
                write!(f, "no {name} in module {module}")
            }
            ParseErrorKind::PrivateInModule { name, module } => {
                write!(f, "{name} is private in module {module}")
            }
            ParseErrorKind::MisplacedPub => {
                write!(
                    f,
                    "'pub' must come before 'const', 'fn', 'struct', 'enum' or 'trait'"
                )
            }
            ParseErrorKind::PubInBlock => write!(f, "'pub' cannot be used in a block"),
            ParseErrorKind::PubInTrait => write!(f, "methods of a trait cannot have 'pub'"),
            ParseErrorKind::ConstInBlock => write!(f, "'const' cannot be used in a block"),
            ParseErrorKind::TestInBlock => {
                write!(f, "a test can only be at the top level of a file")
            }
            ParseErrorKind::OrWithLet => write!(f, "'||' next to 'let' needs parentheses"),
            ParseErrorKind::IsConstant(name) => write!(f, "{name} is a constant"),
            ParseErrorKind::NotAFormat => f.write_str(NOT_A_FORMAT),
            ParseErrorKind::UnknownModule(name) => write!(f, "unknown module: {name}"),
            ParseErrorKind::AlreadyDeclared(name) => write!(f, "{name} is already declared"),
            ParseErrorKind::BreakOutsideLoop => write!(f, "'break' outside of a loop"),
            ParseErrorKind::ContinueOutsideLoop => write!(f, "'continue' outside of a loop"),
            ParseErrorKind::TooDeep => {
                write!(f, "nesting is too deep, the limit is {MAX_DEPTH}")
            }
        }
    }
}

type StructFields = (Vec<(String, Pos, Expr)>, Option<Box<Expr>>);

// `shapes::circle as c` in `use shapes::circle as c;`, each word with its
// position.
#[derive(Clone)]
pub struct UsePath {
    pub words: Vec<(Pos, String)>,
    pub new_name: Option<(Pos, String)>,
}

// What a path in `use` stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    // The module, such as `shapes::circle`.
    pub module: String,
    // The last word of the path: the name from the module, or that of the
    // module itself if `whole`.
    pub name: String,
    pub pos: Pos,
    // What the file calls it: the name after `as`, or else `name`.
    pub local: String,
    pub local_pos: Pos,
    pub whole: bool,
}

// A name declared outside of blocks, with the one that it has in the whole
// program, such as `area#1@geo`.
#[derive(Debug, Clone)]
pub struct Declared {
    pub kind: Kind,
    // Whether other files see it.
    pub is_pub: bool,
    pub name: String,
    pub own: String,
    pub pos: Pos,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Const,
    Fn,
    Type,
}

impl Kind {
    // Constants and functions share their names, but not with types.
    fn is_value(self) -> bool {
        self != Kind::Type
    }

    fn entry(self, name: String, own: String) -> Name {
        match self {
            Kind::Const => Name::Const(name, own),
            Kind::Fn => Name::Fn(name, own),
            Kind::Type => Name::Type(name, own),
        }
    }
}

// The names that are known outside of blocks. A line of the REPL starts with
// those of the earlier ones.
#[derive(Debug, Clone, Default)]
pub struct Names {
    // A later one hides an earlier one.
    entries: Vec<Name>,
    // The modules that `use` gives whole, by the names that they have here.
    modules: HashMap<String, String>,
}

impl Names {
    // What the type `name` stands for.
    fn type_own(&self, name: &str) -> Option<&str> {
        self.entries.iter().find_map(|entry| match entry {
            Name::Type(other, own) if other == name => Some(own.as_str()),
            _ => None,
        })
    }
}

// What parsing a file gives.
pub struct Parsed {
    pub program: Result<Program, Vec<ParseError>>,
    // The number after those in the names of the declarations.
    pub next_id: usize,
    // The names that are known at the end.
    pub names: Names,
    // The `uses` whose names the file does not mention.
    pub unused: Vec<Use>,
}

pub struct Parser {
    tokens: Vec<Located>,
    pos: usize,
    // Whether it is a file that another one uses, with only declarations.
    is_module: bool,
    in_fn: bool,
    in_method: bool,
    in_loop: bool,
    // False in the condition of `if` and `while` and after `in`, where
    // `x {` starts the body, not a struct literal.
    struct_literals: bool,
    // Whether `let` can follow `&&`, as in the condition of `if` and `while`
    // but not in parentheses there, which allow struct literals.
    let_conditions: bool,
    // Where the last statement that is an expression starts.
    stmt_start: usize,
    type_names: Vec<(Type, Pos)>,
    trait_names: Vec<(String, Pos)>,
    // The type parameters of the declaration being parsed.
    type_params: Vec<(String, Vec<Bound>)>,
    // The type of the `impl` block being parsed, which `Self` stands for.
    self_type: Option<Type>,
    names: Vec<Name>,
    modules: HashMap<String, String>,
    // Each `use` with the places in `names` of what it gives. They come before
    // the names of any block, so they stay the same.
    uses: Vec<(Use, Range<usize>)>,
    // The places in `names` of those that the program mentions.
    mentioned: HashSet<usize>,
    // The number in the next name of a declaration in a block.
    next_id: usize,
    // The declarations in blocks, which go to the top level.
    items: Vec<Stmt>,
    errors: Vec<ParseError>,
    depth: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Located>) -> Self {
        Self {
            tokens,
            pos: 0,
            is_module: false,
            in_fn: false,
            in_method: false,
            in_loop: false,
            struct_literals: true,
            let_conditions: false,
            stmt_start: 0,
            type_names: Vec::new(),
            trait_names: Vec::new(),
            type_params: Vec::new(),
            self_type: None,
            names: Vec::new(),
            modules: HashMap::new(),
            uses: Vec::new(),
            mentioned: HashSet::new(),
            next_id: 1,
            items: Vec::new(),
            errors: Vec::new(),
            depth: 0,
        }
    }

    // The REPL numbers the declarations in blocks after those of its earlier
    // lines, so that each keeps a name of its own.
    pub fn first_id(mut self, id: usize) -> Self {
        self.next_id = id;
        self
    }

    pub fn module(tokens: Vec<Located>) -> Self {
        Self {
            is_module: true,
            ..Self::new(tokens)
        }
    }

    // The paths in each `use` at the start of the file. `use a::{b, c as d};`
    // has the paths `a::b` and `a::c as d`.
    pub fn uses(&mut self) -> Result<Vec<UsePath>, ParseError> {
        let mut paths = Vec::new();
        while self.peek() == &Token::Use {
            self.advance();
            let mut path = vec![(self.peek_pos(), self.ident("module name after 'use'")?)];
            let mut items = None;
            while items.is_none() && self.peek() == &Token::ColonColon {
                self.advance();
                let word = |p: &mut Self| Ok((p.peek_pos(), p.ident("name from the module")?));
                if self.peek() == &Token::LBrace {
                    self.advance();
                    items = Some(self.list(Token::RBrace, |p| {
                        let mut words = path.clone();
                        words.push(word(p)?);
                        let new_name = p.new_name()?;
                        Ok(UsePath { words, new_name })
                    })?);
                } else {
                    path.push(word(self)?);
                }
            }
            let items = match items {
                Some(items) => items,
                None => vec![UsePath {
                    words: path,
                    new_name: self.new_name()?,
                }],
            };
            self.expect(Token::Semicolon, "';'")?;
            paths.extend(items);
        }
        // Without this the names from it would be reported as unknown.
        if self.peek() == &Token::Pub && self.tokens[self.pos + 1].token == Token::Use {
            return Err(ParseErrorKind::MisplacedPub.at(self.peek_pos()));
        }
        Ok(paths)
    }

    // `as` is a word only here, so that programs can use it as a name.
    fn new_name(&mut self) -> Result<Option<(Pos, String)>, ParseError> {
        if !matches!(self.peek(), Token::Ident(word) if word == "as") {
            return Ok(None);
        }
        self.advance();
        let pos = self.peek_pos();
        Ok(Some((pos, self.ident("new name after 'as'")?)))
    }

    // The constants, functions and types that the file declares, each once.
    pub fn declared(&self) -> Vec<Declared> {
        let mut found = self.items_ahead();
        let mut seen = HashSet::new();
        found.retain(|item| seen.insert((item.kind.is_value(), item.name.clone())));
        found
    }

    // Makes the names in `own`, which the file declares, and those that its
    // `uses` give known in it, after those in `earlier`. `modules` has the
    // names of each module.
    pub fn link(
        &mut self,
        earlier: &Names,
        own: &[Declared],
        uses: &[Use],
        modules: &HashMap<String, Vec<Declared>>,
    ) {
        self.names = earlier.entries.clone();
        self.modules = earlier.modules.clone();
        let mut taken: HashSet<(bool, &str)> = HashSet::new();
        for item in own {
            taken.insert((item.kind.is_value(), &item.name));
            if !item.kind.is_value() {
                if earlier.modules.contains_key(&item.name) {
                    let kind = ParseErrorKind::AlreadyDeclared(item.name.clone());
                    self.errors.push(kind.at(item.pos));
                }
                // It keeps standing for the earlier type, so that the checker
                // finds the duplicate.
                if earlier.type_own(&item.name).is_some() {
                    continue;
                }
            }
            (self.names).push(item.kind.entry(item.name.clone(), item.own.clone()));
        }
        let is_builtin =
            |name: &str| BUILTIN_TYPES.contains(&name) || [OPTION, RESULT].contains(&name);
        for used in uses {
            let declared = &modules[&used.module];
            let Use { name, local, .. } = used;
            let already = ParseErrorKind::AlreadyDeclared(local.clone()).at(used.local_pos);
            let start = self.names.len();
            if used.whole {
                let other =
                    (earlier.modules.get(local)).is_some_and(|module| *module != used.module);
                // `geo::new` would also be a function of a type `geo`.
                if !taken.insert((false, local))
                    || is_builtin(local)
                    || other
                    || earlier.type_own(local).is_some()
                {
                    self.errors.push(already);
                }
                self.modules.insert(local.clone(), used.module.clone());
                for item in declared.iter().filter(|item| item.is_pub) {
                    let name = qualified_name(local, &item.name);
                    self.names.push(item.kind.entry(name, item.own.clone()));
                }
                self.uses.push((used.clone(), start..self.names.len()));
                continue;
            }
            if let Err(kind) = check_visible(declared, name, &used.module) {
                self.errors.push(kind.at(used.pos));
            }
            // The checker reports a declaration with a name of these.
            let builtin = local != name && (is_builtin(local) || is_builtin_trait(local));
            let found = (declared.iter()).filter(|item| item.is_pub && item.name == *name);
            for item in found {
                let other = if item.kind.is_value() {
                    local != name && long_name(local).is_some()
                } else {
                    builtin
                        || earlier.modules.contains_key(local)
                        || earlier.type_own(local).is_some_and(|own| own != item.own)
                };
                if !taken.insert((item.kind.is_value(), local)) || other {
                    self.errors.push(already);
                    break;
                }
                self.names
                    .push(item.kind.entry(local.clone(), item.own.clone()));
            }
            self.uses.push((used.clone(), start..self.names.len()));
        }
        let whole = (self.modules.iter())
            .map(|(name, module)| (name.as_str(), modules[module].as_slice()))
            .collect();
        let tokens = mem::take(&mut self.tokens);
        let start = self.pos;
        self.tokens = join_paths(tokens, start, &whole, &mut self.errors);
    }

    // Parses a program that is one file. On a syntax error the parser skips
    // to the next statement and goes on, so it returns all errors, not only
    // the first.
    pub fn parse(mut self) -> Result<Program, Vec<ParseError>> {
        let own = self.declared();
        self.link(&Names::default(), &own, &[], &HashMap::new());
        self.parse_file().program
    }

    pub fn parse_file(mut self) -> Parsed {
        let (mut stmts, expr) = self.sequence(true);
        stmts.append(&mut self.items);
        let program = if self.errors.is_empty() {
            Ok(Program {
                stmts,
                expr,
                type_names: self.type_names,
                trait_names: self.trait_names,
            })
        } else {
            Err(self.errors)
        };
        let names = Names {
            entries: self.names,
            modules: self.modules,
        };
        let mut unused = Vec::new();
        for (used, mut places) in self.uses {
            if !places.any(|i| self.mentioned.contains(&i)) {
                unused.push(used);
            }
        }
        Parsed {
            program,
            next_id: self.next_id,
            names,
            unused,
        }
    }

    fn block(&mut self) -> Result<Block, ParseError> {
        let outer = self.names.len();
        self.declare_items(outer);
        let (stmts, expr) = self.with_struct_literals(true, |p| Ok(p.sequence(false)))?;
        self.names.truncate(outer);
        self.expect(Token::RBrace, "'}'")?;
        Ok(Block {
            stmts,
            expr: expr.map(Box::new),
        })
    }

    // Stops at the end of input or, inside a block, at `}`. Errors in the
    // statements are recorded, so a block always fails only at the end of input.
    fn sequence(&mut self, top_level: bool) -> (Vec<Stmt>, Option<Expr>) {
        let mut stmts = Vec::new();
        let mut only_declarations = top_level && self.is_module;
        loop {
            // The statement is parsed even if `pub` is wrong here.
            let mut misplaced = false;
            if self.peek() == &Token::Pub {
                let pos = self.peek_pos();
                self.advance();
                misplaced = !matches!(
                    self.peek(),
                    Token::Const | Token::Fn | Token::Struct | Token::Enum | Token::Trait
                );
                if misplaced {
                    self.errors.push(ParseErrorKind::MisplacedPub.at(pos));
                } else if !top_level {
                    self.errors.push(ParseErrorKind::PubInBlock.at(pos));
                }
            }
            let start = self.pos;
            self.stmt_start = start;
            let pos = self.peek_pos();
            if only_declarations
                && !misplaced
                && !self.at_test()
                && !matches!(
                    self.peek(),
                    Token::Eof
                        | Token::RBrace
                        | Token::Use
                        | Token::Const
                        | Token::Fn
                        | Token::Struct
                        | Token::Enum
                        | Token::Impl
                        | Token::Trait
                )
            {
                self.errors.push(ParseErrorKind::CodeInModule.at(pos));
                only_declarations = false;
            }
            let stmt = match self.peek() {
                Token::Eof => return (stmts, None),
                Token::RBrace if !top_level => return (stmts, None),
                Token::RBrace => Err(ParseErrorKind::Unexpected(Token::RBrace).at(pos)),
                Token::Let => self.let_stmt(),
                Token::Const => self.const_decl(top_level),
                Token::Fn => self.declaration(top_level, Self::fn_decl),
                Token::Struct => self.declaration(top_level, Self::struct_decl),
                Token::Enum => self.declaration(top_level, Self::enum_decl),
                Token::Impl => self.declaration(top_level, Self::impl_decl),
                Token::Trait => self.declaration(top_level, Self::trait_decl),
                Token::Use => Err(ParseErrorKind::LateUse.at(pos)),
                _ if self.at_test() => {
                    if !top_level {
                        self.errors.push(ParseErrorKind::TestInBlock.at(pos));
                    }
                    self.declaration(top_level, Self::test_decl)
                }
                _ => match self.expr() {
                    Ok(value) => {
                        let pos = self.peek_pos();
                        match self.peek() {
                            Token::Semicolon => {
                                self.advance();
                                Ok(Stmt::Expr(value))
                            }
                            Token::Eof => return (stmts, Some(value)),
                            Token::RBrace if !top_level => return (stmts, Some(value)),
                            // A stray `}` is reported on the next iteration.
                            Token::RBrace => Ok(Stmt::Expr(value)),
                            _ if is_block_like(&value) => Ok(Stmt::Expr(value)),
                            token if top_level => {
                                Err(ParseErrorKind::Unexpected(token.clone()).at(pos))
                            }
                            token => Err(ParseErrorKind::Expected {
                                what: "'}'",
                                found: token.clone(),
                            }
                            .at(pos)),
                        }
                    }
                    Err(error) => Err(error),
                },
            };
            match stmt {
                Ok(
                    stmt @ (Stmt::Fn(_)
                    | Stmt::Struct(_)
                    | Stmt::Enum(_)
                    | Stmt::Impl(_)
                    | Stmt::Trait(_)),
                ) if !top_level => {
                    self.items.push(stmt);
                }
                Ok(stmt) => {
                    match &stmt {
                        Stmt::Let { name, .. } => self.names.push(Name::Var(name.clone())),
                        Stmt::LetPattern { pattern, .. } => self.bind(pattern),
                        _ => {}
                    }
                    stmts.push(stmt);
                }
                Err(error) => self.recover(error, start),
            }
        }
    }

    // `test` is a word only before a string, so that programs can use it as a
    // name.
    fn at_test(&self) -> bool {
        is_test(&self.tokens[self.pos..])
    }

    // A declaration in a block sees nothing of the code around it but other
    // declarations, so it is parsed as one at the top level is.
    fn declaration(
        &mut self,
        top_level: bool,
        parse: fn(&mut Self) -> Result<Stmt, ParseError>,
    ) -> Result<Stmt, ParseError> {
        if top_level {
            return parse(self);
        }
        let in_fn = mem::take(&mut self.in_fn);
        let in_method = mem::take(&mut self.in_method);
        let in_loop = mem::take(&mut self.in_loop);
        let type_params = mem::take(&mut self.type_params);
        let self_type = self.self_type.take();
        let result = parse(self);
        self.in_fn = in_fn;
        self.in_method = in_method;
        self.in_loop = in_loop;
        self.type_params = type_params;
        self.self_type = self_type;
        result
    }

    // Gives a name of its own to each function and type that the block
    // starting at the current token declares, and the same one to two
    // declarations of a name there, so that the checker reports them.
    // `outer` is where the names of the block start.
    fn declare_items(&mut self, outer: usize) {
        for Declared { kind, name, .. } in self.items_ahead() {
            let declared = self.names[outer..].iter().any(|entry| match entry {
                Name::Const(other, _) | Name::Fn(other, _) => kind.is_value() && *other == name,
                Name::Type(other, _) => !kind.is_value() && *other == name,
                _ => false,
            });
            if declared {
                continue;
            }
            let own = format!("{name}#{}", self.next_id);
            self.next_id += 1;
            self.names.push(kind.entry(name, own));
        }
    }

    // The functions and types that the rest of the block or of the file
    // declares, not yet with names of their own.
    fn items_ahead(&self) -> Vec<Declared> {
        let mut depth = 0;
        let mut found = Vec::new();
        for (i, located) in self.tokens.iter().enumerate().skip(self.pos) {
            let next = self.tokens.get(i + 1).map(|t| &t.token);
            match (&located.token, next) {
                (Token::Eof, _) => break,
                (Token::LBrace, _) => depth += 1,
                (Token::RBrace, _) if depth == 0 => break,
                (Token::RBrace, _) => depth -= 1,
                (
                    token @ (Token::Const | Token::Fn | Token::Struct | Token::Enum | Token::Trait),
                    Some(Token::Ident(name)),
                ) if depth == 0 => {
                    found.push(Declared {
                        kind: match token {
                            Token::Const => Kind::Const,
                            Token::Fn => Kind::Fn,
                            _ => Kind::Type,
                        },
                        is_pub: i > 0 && self.tokens[i - 1].token == Token::Pub,
                        name: name.clone(),
                        own: name.clone(),
                        pos: self.tokens[i + 1].pos,
                    });
                }
                _ => {}
            }
        }
        found
    }

    // The variables that `pattern` binds, which are in scope from now on.
    fn bind(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::Bind {
                name, subpattern, ..
            } => {
                self.names.push(Name::Var(name.clone()));
                if let Some(subpattern) = subpattern {
                    self.bind(subpattern);
                }
            }
            PatternKind::Variant { fields, .. }
            | PatternKind::Tuple(fields)
            | PatternKind::Or(fields) => {
                for field in fields {
                    self.bind(field);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for (_, _, field) in fields {
                    self.bind(field);
                }
            }
            _ => {}
        }
    }

    // What the name of a variable, constant, function or built-in variant in
    // an expression stands for.
    fn value_name(&mut self, name: String) -> String {
        if let Some(variant) = long_name(&name) {
            return variant.to_string();
        }
        let mut in_body = false;
        for (i, entry) in self.names.iter().enumerate().rev() {
            match entry {
                Name::Var(var) if *var == name && !in_body => break,
                Name::Const(f, own) | Name::Fn(f, own) if *f == name => {
                    self.mentioned.insert(i);
                    return own.clone();
                }
                Name::Body => in_body = true,
                _ => {}
            }
        }
        self.other_name(name)
    }

    // `geo::Point` where a function goes, or `geo::area` where a type goes,
    // with the name of its own, so that the checker does not find it.
    fn other_name(&mut self, name: String) -> String {
        if name.contains("::") {
            for (i, entry) in self.names.iter().enumerate() {
                if let Name::Const(other, own) | Name::Fn(other, own) | Name::Type(other, own) =
                    entry
                    && *other == name
                {
                    self.mentioned.insert(i);
                    return own.clone();
                }
            }
        }
        name
    }

    // What the name of a declared constant or function stands for, which no
    // variable hides.
    fn declared_name(&mut self, name: String) -> String {
        for (i, entry) in self.names.iter().enumerate().rev() {
            if let Name::Const(f, own) | Name::Fn(f, own) = entry
                && *f == name
            {
                self.mentioned.insert(i);
                return own.clone();
            }
        }
        name
    }

    fn type_name(&mut self, name: String) -> String {
        for (i, entry) in self.names.iter().enumerate().rev() {
            if let Name::Type(ty, own) = entry
                && *ty == name
            {
                self.mentioned.insert(i);
                return own.clone();
            }
        }
        self.other_name(name)
    }

    // Records the error and skips the rest of the broken statement: up to and
    // including `;`, or up to a `}` that the statement did not open, `let` or a
    // declaration, unless they are inside brackets opened while skipping. A
    // statement such as `match` or `fn` also ends at the `}` of its body.
    fn recover(&mut self, error: ParseError, start: usize) {
        // The failed rule may have consumed the token it complains about.
        // Step back to it: it may be the `;` or `}` to stop at.
        while self.peek_pos() > error.pos {
            self.pos -= 1;
        }
        // An unclosed block fails at the end of input in every enclosing
        // block too. Report it once.
        if self.errors.last().is_none_or(|last| last.pos != error.pos) {
            self.errors.push(error);
        }
        let mut open = Vec::new();
        for located in self.tokens.iter().take(self.pos).skip(start) {
            track_bracket(&mut open, &located.token);
        }
        // How many of the open brackets were there before the error. They may
        // be what is broken, as in `f(1;`, so they do not hide where to stop.
        let mut before = open.len();
        let ends_at_brace = matches!(
            self.tokens[start].token,
            Token::LBrace
                | Token::If
                | Token::While
                | Token::Loop
                | Token::For
                | Token::Match
                | Token::Fn
                | Token::Struct
                | Token::Enum
                | Token::Impl
                | Token::Trait
        ) || is_test(&self.tokens[start..]);
        // If the statement fails on its first token, skip that token,
        // otherwise the same error would repeat forever.
        let mut skip = self.pos == start;
        loop {
            let token = self.peek().clone();
            let next = self.tokens.get(self.pos + 1).map(|t| &t.token);
            let in_braces = open.contains(&Token::LBrace);
            let can_stop = !skip && open.len() <= before;
            match token {
                Token::Eof => return,
                Token::RBrace if !skip && !in_braces => return,
                // A `;` in the braces of the statement does not end it, as in
                // `struct P { x: int; y: int }`.
                Token::Semicolon if can_stop && !in_braces => {
                    self.advance();
                    return;
                }
                Token::Let
                | Token::Const
                | Token::Struct
                | Token::Enum
                | Token::Impl
                | Token::Trait
                | Token::Use
                    if can_stop =>
                {
                    return;
                }
                // Before a field or a parameter it does not start a statement.
                Token::Pub
                    if can_stop
                        && !in_braces
                        && matches!(
                            next,
                            Some(
                                Token::Const
                                    | Token::Fn
                                    | Token::Struct
                                    | Token::Enum
                                    | Token::Trait
                            )
                        ) =>
                {
                    return;
                }
                // Without a name it is a function type or an anonymous function.
                Token::Fn if can_stop && next != Some(&Token::LParen) => return,
                _ if can_stop && self.at_test() => return,
                _ => {}
            }
            skip = false;
            self.advance();
            track_bracket(&mut open, &token);
            before = before.min(open.len());
            if token == Token::RBrace
                && open.is_empty()
                && ends_at_brace
                && self.peek() != &Token::Else
            {
                return;
            }
        }
    }

    fn let_stmt(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        if !self.name_ahead(&[Token::Colon, Token::Eq]) {
            return self.let_pattern_stmt();
        }
        let mutable = self.mutable();
        let pos = self.peek_pos();
        let name = self.ident("variable name after 'let'")?;
        self.check_variable(&name, pos);
        let ty = if self.peek() == &Token::Colon {
            self.advance();
            Some(self.binding_type()?)
        } else {
            None
        };
        self.expect(Token::Eq, "'='")?;
        let value = self.expr()?;
        self.expect(Token::Semicolon, "';'")?;
        Ok(Stmt::Let {
            name,
            mutable,
            ty,
            value,
            pos,
        })
    }

    fn let_pattern_stmt(&mut self) -> Result<Stmt, ParseError> {
        let pattern = self.pattern()?;
        let ty = if self.peek() == &Token::Colon {
            self.advance();
            Some(self.ty()?)
        } else {
            None
        };
        self.expect(Token::Eq, "'='")?;
        let value = self.expr()?;
        let else_pos = self.peek_pos();
        let else_branch = if self.peek() == &Token::Else {
            self.advance();
            self.expect(Token::LBrace, "'{' after 'else'")?;
            Some(ExprKind::Block(self.block()?).at(else_pos))
        } else {
            None
        };
        self.expect(Token::Semicolon, "';'")?;
        Ok(Stmt::LetPattern {
            pattern,
            ty,
            value,
            else_branch,
        })
    }

    // It is parsed even in a block, where it is an error.
    fn const_decl(&mut self, top_level: bool) -> Result<Stmt, ParseError> {
        if !top_level {
            let kind = ParseErrorKind::ConstInBlock;
            self.errors.push(kind.at(self.peek_pos()));
        }
        self.advance();
        let pos = self.peek_pos();
        let what = "constant name after 'const'";
        let name = self.ident(what)?;
        if name == "_" {
            let found = Token::Ident(name);
            return Err(ParseErrorKind::Expected { what, found }.at(pos));
        }
        self.check_free(&name, pos);
        self.expect(Token::Colon, "':'")?;
        let ty = self.ty()?;
        self.expect(Token::Eq, "'='")?;
        let value = self.expr()?;
        self.expect(Token::Semicolon, "';'")?;
        Ok(Stmt::Const(ConstDecl {
            name: self.declared_name(name),
            pos,
            ty,
            value,
        }))
    }

    // Reports a constant, a function or a variable `name` that would hide a
    // built-in variant, as then `None` in a pattern would match every value.
    fn check_free(&mut self, name: &str, pos: Pos) {
        if long_name(name).is_some() {
            let kind = ParseErrorKind::AlreadyDeclared(name.to_string());
            self.errors.push(kind.at(pos));
        }
    }

    // A variable cannot hide a constant either, as then its name in a pattern
    // would look like a comparison with the constant.
    fn check_variable(&mut self, name: &str, pos: Pos) {
        self.check_free(name, pos);
        if self.is_constant(name) {
            let kind = ParseErrorKind::IsConstant(name.to_string());
            self.errors.push(kind.at(pos));
        }
    }

    fn is_constant(&self, name: &str) -> bool {
        let found = self.names.iter().rev().find_map(|entry| match entry {
            Name::Const(other, _) if other == name => Some(true),
            Name::Fn(other, _) if other == name => Some(false),
            _ => None,
        });
        found == Some(true)
    }

    // Whether a variable name comes next, after `mut` if there is one, and
    // is followed by one of `next`.
    fn name_ahead(&self, next: &[Token]) -> bool {
        let at = |i: usize| self.tokens.get(self.pos + i).map(|t| &t.token);
        let i = usize::from(self.peek() == &Token::Mut);
        matches!(at(i), Some(Token::Ident(name)) if long_name(name).is_none())
            && at(i + 1).is_some_and(|t| next.contains(t))
    }

    fn fn_decl(&mut self) -> Result<Stmt, ParseError> {
        let mut decl = self.function(None)?;
        self.check_free(&decl.name, decl.pos);
        decl.name = self.declared_name(decl.name);
        Ok(Stmt::Fn(decl))
    }

    fn test_decl(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.plain_string("test name without '{}'")?;
        // A word only here, as `test` is.
        let fails = match self.peek() {
            Token::Ident(word) if word == "fails" => {
                self.advance();
                Some(self.plain_string("error in quotes without '{}' after 'fails'")?)
            }
            _ => None,
        };
        self.expect(Token::LBrace, "'{'")?;
        let body = self.fn_body(&[], false)?;
        let function = FnDecl {
            name,
            pos,
            params: Vec::new(),
            ret: Type::Unit,
            body,
        };
        Ok(Stmt::Test(TestDecl { function, fails }))
    }

    fn plain_string(&mut self, what: &'static str) -> Result<String, ParseError> {
        let pos = self.peek_pos();
        match self.peek().clone() {
            Token::Str(text) => {
                self.advance();
                Ok(text)
            }
            found => Err(ParseErrorKind::Expected { what, found }.at(pos)),
        }
    }

    // `receiver` is the type of the `impl` block that declares the function.
    fn function(&mut self, receiver: Option<&Type>) -> Result<FnDecl, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.ident("function name after 'fn'")?;
        let outer = self.type_params.len();
        let result = self
            .type_params()
            .and_then(|_| self.signature_and_body(name, pos, receiver));
        self.type_params.truncate(outer);
        result
    }

    fn signature_and_body(
        &mut self,
        name: String,
        pos: Pos,
        receiver: Option<&Type>,
    ) -> Result<FnDecl, ParseError> {
        self.expect(Token::LParen, "'('")?;
        let receiver = receiver.filter(|_| self.takes_self());
        let (params, ret) = self.signature(receiver)?;
        self.expect(Token::LBrace, "'{'")?;
        let body = self.fn_body(&params, receiver.is_some())?;
        Ok(FnDecl {
            name,
            pos,
            params,
            ret,
            body,
        })
    }

    fn fn_body(&mut self, params: &[Param], is_method: bool) -> Result<Block, ParseError> {
        self.in_fn = true;
        self.in_method = is_method;
        let outer = self.names.len();
        self.names.push(Name::Body);
        (self.names).extend(params.iter().map(|p| Name::Var(p.name.clone())));
        let body = self.nested(Self::block);
        self.names.truncate(outer);
        self.in_fn = false;
        self.in_method = false;
        body
    }

    // The parameters after `(`, the first one `self` if there is a
    // `receiver`, and the return type.
    fn signature(&mut self, mut receiver: Option<&Type>) -> Result<(Vec<Param>, Type), ParseError> {
        let params = self.list(Token::RParen, |p| match receiver.take() {
            Some(ty) => p.self_param(ty),
            None => p.param(),
        })?;
        // Only a declared function can return a reference, as the checker
        // knows from its parameters where the reference leads.
        let ret = if self.peek() == &Token::Arrow {
            self.advance();
            self.binding_type()?
        } else {
            Type::Unit
        };
        Ok((params, ret))
    }

    // Whether the parameters start with `self`, `mut self`, `&self` or
    // `&mut self`.
    fn takes_self(&self) -> bool {
        let mut next = self.pos;
        if self.peek() == &Token::Amp {
            next += 1;
        }
        if self.tokens.get(next).is_some_and(|t| t.token == Token::Mut) {
            next += 1;
        }
        self.tokens
            .get(next)
            .is_some_and(|t| t.token == Token::SelfValue)
    }

    fn self_param(&mut self, ty: &Type) -> Result<Param, ParseError> {
        let borrowed = self.peek() == &Token::Amp;
        if borrowed {
            self.advance();
        }
        let mutable = self.mutable();
        let pos = self.peek_pos();
        self.expect(Token::SelfValue, "'self'")?;
        let mut ty = ty.clone();
        if borrowed {
            ty = Type::Ref {
                target: Box::new(ty),
                mutable,
            };
        }
        Ok(Param {
            name: "self".to_string(),
            mutable: mutable && !borrowed,
            ty,
            pos,
        })
    }

    fn impl_decl(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        let result = self.type_params().and_then(|_| self.impl_body());
        self.type_params.clear();
        self.self_type = None;
        result
    }

    fn impl_body(&mut self) -> Result<Stmt, ParseError> {
        let mut of = None;
        let mut pos = self.peek_pos();
        let name = self.path("type or trait name after 'impl'")?;
        let ty = if self.peek() == &Token::For {
            self.advance();
            of = Some(self.trait_name(name, pos));
            pos = self.peek_pos();
            match self.peek() {
                Token::Ident(_) | Token::LBracket | Token::LParen | Token::Fn => self.ty()?,
                found => {
                    return Err(ParseErrorKind::Expected {
                        what: "type name after 'for'",
                        found: found.clone(),
                    }
                    .at(pos));
                }
            }
        } else if BUILTIN_TYPES.contains(&name.as_str()) {
            return Err(ParseErrorKind::BuiltinImpl(name).at(pos));
        } else {
            self.named_type(name, pos)?
        };
        let Some(name) = ty.impl_name().map(str::to_string) else {
            return Err(ParseErrorKind::ImplFor(ty).at(pos));
        };
        self.self_type = Some(ty.clone());
        let mut private = Vec::new();
        let methods = self.fn_list(|p, public| {
            // The methods of a trait are seen wherever the trait is.
            if of.is_some() {
                p.no_pub(public);
            }
            let method = p.function(Some(&ty))?;
            if of.is_none() && public.is_none() {
                private.push(method.name.clone());
            }
            Ok(method)
        })?;
        Ok(Stmt::Impl(ImplDecl {
            of,
            name,
            pos,
            ty,
            methods,
            private,
        }))
    }

    fn trait_decl(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.ident("trait name after 'trait'")?;
        let name = self.type_name(name);
        let needs = self.bounds()?;
        let ty = Type::Param {
            name: "Self".to_string(),
            bounds: vec![Bound::Trait(name.clone())],
        };
        self.self_type = Some(ty.clone());
        let methods = self.fn_list(|p, public| {
            p.no_pub(public);
            p.trait_method(&ty)
        });
        self.self_type = None;
        Ok(Stmt::Trait(TraitDecl {
            name,
            pos,
            needs,
            methods: methods?,
        }))
    }

    // `fn area(&self) -> int;`, or with a body instead of `;`.
    fn trait_method(&mut self, receiver: &Type) -> Result<Signature, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.ident("function name after 'fn'")?;
        self.expect(Token::LParen, "'('")?;
        // The type of `self` is what a call finds the method by.
        if !self.takes_self() {
            return Err(ParseErrorKind::Expected {
                what: "'self'",
                found: self.peek().clone(),
            }
            .at(self.peek_pos()));
        }
        let (params, ret) = self.signature(Some(receiver))?;
        let ty = Type::Fn {
            params: params.iter().map(|p| p.ty.clone()).collect(),
            ret: Box::new(ret.clone()),
            mutable: false,
        };
        let default = if self.peek() == &Token::LBrace {
            self.advance();
            let body = self.fn_body(&params, true)?;
            Some(FnDecl {
                name: name.clone(),
                pos,
                params,
                ret,
                body,
            })
        } else {
            self.expect(Token::Semicolon, "';' or '{'")?;
            None
        };
        Ok(Signature {
            name,
            pos,
            ty,
            default,
        })
    }

    fn no_pub(&mut self, public: Option<Pos>) {
        if let Some(pos) = public {
            self.errors.push(ParseErrorKind::PubInTrait.at(pos));
        }
    }

    // The functions in the braces of `impl` or `trait`, each parsed by
    // `function`, which also takes the place of `pub` before it. A broken one, or
    // anything else in the block, is skipped as a statement would be, so
    // the functions after it are still parsed.
    fn fn_list<T>(
        &mut self,
        mut function: impl FnMut(&mut Self, Option<Pos>) -> Result<T, ParseError>,
    ) -> Result<Vec<T>, ParseError> {
        self.expect(Token::LBrace, "'{'")?;
        let mut functions = Vec::new();
        loop {
            let mut public = None;
            if self.peek() == &Token::Pub && self.tokens[self.pos + 1].token == Token::Fn {
                public = Some(self.peek_pos());
                self.advance();
            }
            let start = self.pos;
            match self.peek() {
                Token::RBrace => {
                    self.advance();
                    return Ok(functions);
                }
                Token::Fn => match function(self, public) {
                    Ok(function) => functions.push(function),
                    Err(error) => self.recover(error, start),
                },
                other => {
                    let error = ParseErrorKind::Expected {
                        what: "'fn' or '}'",
                        found: other.clone(),
                    }
                    .at(self.peek_pos());
                    // Nothing is left to skip.
                    if other == &Token::Eof {
                        return Err(error);
                    }
                    self.recover(error, start);
                }
            }
        }
    }

    // The checker reports a name that is not that of a trait, which may be
    // declared later.
    fn trait_name(&mut self, name: String, pos: Pos) -> String {
        let name = self.type_name(name);
        self.trait_names.push((name.clone(), pos));
        name
    }

    fn struct_decl(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.ident("struct name after 'struct'")?;
        let name = self.type_name(name);
        let result = self.type_params().and_then(|type_params| {
            self.expect(Token::LBrace, "'{'")?;
            let fields = self.list(Token::RBrace, Self::struct_field)?;
            Ok(Stmt::Struct(StructDecl {
                name,
                pos,
                type_params,
                fields,
            }))
        });
        self.type_params.clear();
        result
    }

    fn enum_decl(&mut self) -> Result<Stmt, ParseError> {
        self.advance();
        let pos = self.peek_pos();
        let name = self.ident("enum name after 'enum'")?;
        let name = self.type_name(name);
        let result = self.type_params().and_then(|type_params| {
            self.expect(Token::LBrace, "'{'")?;
            let variants = self.list(Token::RBrace, Self::variant)?;
            Ok(Stmt::Enum(EnumDecl {
                name,
                pos,
                type_params,
                variants,
            }))
        });
        self.type_params.clear();
        result
    }

    // `<A, B: Shape + Ord>` after the name of a declaration, which makes `A` and `B`
    // types until its end. A method cannot reuse a type parameter of its
    // `impl`, which its parameters may already have.
    fn type_params(&mut self) -> Result<Vec<(String, Vec<Bound>)>, ParseError> {
        if self.peek() != &Token::Lt {
            return Ok(Vec::new());
        }
        self.advance();
        let params = self.list(Token::Gt, |p| {
            let pos = p.peek_pos();
            let name = p.ident("type parameter name")?;
            if p.type_params.iter().any(|(n, _)| *n == name) {
                return Err(ParseErrorKind::DuplicateTypeParam(name).at(pos));
            }
            let bounds = p.bounds()?;
            p.type_params.push((name.clone(), bounds.clone()));
            Ok((name, bounds))
        })?;
        Ok(params)
    }

    // `: Shape + Ord`, or nothing.
    fn bounds(&mut self) -> Result<Vec<Bound>, ParseError> {
        let mut bounds = Vec::new();
        let mut more = self.peek() == &Token::Colon;
        while more {
            self.advance();
            let pos = self.peek_pos();
            let name = self.path("bound")?;
            bounds.push(match name.as_str() {
                "Eq" => Bound::Eq,
                "Ord" => Bound::Ord,
                _ => Bound::Trait(self.trait_name(name, pos)),
            });
            more = self.peek() == &Token::Plus;
        }
        Ok(bounds)
    }

    fn variant(&mut self) -> Result<Variant, ParseError> {
        let pos = self.peek_pos();
        let name = self.ident("variant name")?;
        let (fields, names) = match self.peek() {
            Token::LParen => {
                self.advance();
                // `A()` would be a function that makes `A`, unlike `A`.
                if self.peek() == &Token::RParen {
                    return Err(ParseErrorKind::Expected {
                        what: "type",
                        found: Token::RParen,
                    }
                    .at(self.peek_pos()));
                }
                (self.list(Token::RParen, Self::ty)?, Vec::new())
            }
            Token::LBrace => {
                self.advance();
                // Without fields, `A {}` would be `A` written another way.
                if self.peek() == &Token::RBrace {
                    return Err(ParseErrorKind::Expected {
                        what: "field name",
                        found: Token::RBrace,
                    }
                    .at(self.peek_pos()));
                }
                let fields = self.list(Token::RBrace, Self::field)?;
                (fields.into_iter())
                    .map(|field| (field.ty, (field.name, field.pos)))
                    .unzip()
            }
            _ => (Vec::new(), Vec::new()),
        };
        Ok(Variant {
            name,
            pos,
            fields,
            names,
        })
    }

    fn field(&mut self) -> Result<Field, ParseError> {
        self.field_with(Self::ty)
    }

    // A field of a struct can hold a reference, unlike one of a variant.
    fn struct_field(&mut self) -> Result<Field, ParseError> {
        let is_pub = self.peek() == &Token::Pub;
        if is_pub {
            self.advance();
        }
        let field = self.field_with(Self::binding_type)?;
        Ok(Field { is_pub, ..field })
    }

    fn field_with(
        &mut self,
        ty: fn(&mut Self) -> Result<Type, ParseError>,
    ) -> Result<Field, ParseError> {
        let pos = self.peek_pos();
        let name = self.ident("field name")?;
        self.expect(Token::Colon, "':'")?;
        let ty = ty(self)?;
        Ok(Field {
            name,
            is_pub: false,
            ty,
            pos,
        })
    }

    fn param(&mut self) -> Result<Param, ParseError> {
        self.param_with_type(true)
    }

    // The parameter of a closure may leave out its type, which is then
    // `Type::Never` until the checker finds it.
    fn closure_param(&mut self) -> Result<Param, ParseError> {
        self.param_with_type(false)
    }

    fn param_with_type(&mut self, required: bool) -> Result<Param, ParseError> {
        let mutable = self.mutable();
        let pos = self.peek_pos();
        let name = self.ident("parameter name")?;
        self.check_variable(&name, pos);
        let ty = if required || self.peek() == &Token::Colon {
            self.expect(Token::Colon, "':'")?;
            self.binding_type()?
        } else {
            Type::Never
        };
        Ok(Param {
            name,
            mutable,
            ty,
            pos,
        })
    }

    fn ret_type(&mut self) -> Result<Type, ParseError> {
        if self.peek() == &Token::Arrow {
            self.advance();
            self.ty()
        } else {
            Ok(Type::Unit)
        }
    }

    fn ty(&mut self) -> Result<Type, ParseError> {
        let pos = self.peek_pos();
        match self.advance() {
            Token::Ident(name) if self.peek() == &Token::ColonColon => {
                self.check_module(&name, pos)?;
                self.named_type(name, pos)
            }
            Token::Ident(name) => match name.as_str() {
                "int" => Ok(Type::Int),
                "float" => Ok(Type::Float),
                "bool" => Ok(Type::Bool),
                "str" => Ok(Type::Str),
                "char" => Ok(Type::Char),
                "Range" => Ok(Type::Range),
                MAP => self.map_type(name, pos),
                _ => match self.type_params.iter().find(|(n, _)| *n == name) {
                    Some((_, bounds)) => Ok(Type::Param {
                        name,
                        bounds: bounds.clone(),
                    }),
                    None => self.named_type(name, pos),
                },
            },
            Token::SelfType => self.self_type(pos),
            Token::LParen if self.peek() == &Token::RParen => {
                self.advance();
                Ok(Type::Unit)
            }
            Token::LParen => self.nested(|p| {
                let first = p.ty()?;
                p.tuple(first, Self::ty, Type::Tuple)
            }),
            Token::LBracket => self.nested(Self::array_type),
            Token::Fn => self.nested(Self::fn_type),
            Token::Amp => Err(ParseErrorKind::MisplacedRef.at(pos)),
            other => Err(ParseErrorKind::Expected {
                what: "type",
                found: other,
            }
            .at(pos)),
        }
    }

    // `Map<K, V>`. With another number of type arguments it is left to the
    // checker, which reports it as it does for a declared type.
    fn map_type(&mut self, name: String, pos: Pos) -> Result<Type, ParseError> {
        match self.named_type(name, pos)? {
            Type::Named(_, args) if args.len() == 2 => {
                let [key, value] = args.try_into().expect("two type arguments");
                let ty = Type::Map(Box::new(key), Box::new(value));
                let written = self.type_names.last_mut().expect("pushed by named_type");
                written.0 = ty.clone();
                Ok(ty)
            }
            ty => Ok(ty),
        }
    }

    // A struct or an enum, with type arguments if `<` follows its name.
    fn named_type(&mut self, name: String, pos: Pos) -> Result<Type, ParseError> {
        let name = self.type_name(name);
        let args = if self.peek() == &Token::Lt {
            self.advance();
            self.nested(|p| p.list(Token::Gt, Self::ty))?
        } else {
            Vec::new()
        };
        let ty = Type::Named(name, args);
        self.type_names.push((ty.clone(), pos));
        Ok(ty)
    }

    // The type of a parameter or a variable, the only types that can be
    // references.
    fn binding_type(&mut self) -> Result<Type, ParseError> {
        if self.peek() != &Token::Amp {
            return self.ty();
        }
        self.advance();
        let mutable = self.mutable();
        Ok(Type::Ref {
            target: Box::new(self.ty()?),
            mutable,
        })
    }

    fn array_type(&mut self) -> Result<Type, ParseError> {
        let element = self.ty()?;
        self.expect(Token::RBracket, "']'")?;
        Ok(Type::Array(Box::new(element)))
    }

    fn fn_type(&mut self) -> Result<Type, ParseError> {
        let mutable = self.mutable();
        self.expect(Token::LParen, "'('")?;
        let params = self.list(Token::RParen, Self::binding_type)?;
        let ret = Box::new(self.ret_type()?);
        Ok(Type::Fn {
            params,
            ret,
            mutable,
        })
    }

    // Only a variable, possibly followed by indexes and fields, can be
    // assigned to, or the place behind the reference that a call returns,
    // as in `*f(a) = v` and `f(a).x = v`. A write into any other value,
    // such as `[1, 2][0]`, would be lost with that value. The checker
    // tells whether a call returns a reference.
    fn assign(&mut self, target: Expr, op: Option<BinaryOp>) -> Result<Expr, ParseError> {
        let op_pos = self.peek_pos();
        let token = self.advance();
        let pos = target.pos;
        let target = match target.kind {
            ExprKind::Tuple(items) if op.is_none() => {
                let mut target = parts(items, &token, op_pos)?;
                let value = Box::new(self.expr()?);
                locate_parts(&mut target, &value);
                return Ok(ExprKind::AssignParts { target, value }.at(pos));
            }
            kind => kind.at(pos),
        };
        let mut assignment = assignment(target, op, &token, op_pos)?;
        // Right to left, as `a = b = 1` assigns `b = 1` to `a`.
        *assigned(&mut assignment) = self.expr()?;
        Ok(assignment)
    }

    fn expr(&mut self) -> Result<Expr, ParseError> {
        let target = self.range()?;
        match assignment_op(self.peek()) {
            Some(op) => self.assign(target, op),
            None => Ok(target),
        }
    }

    // `start..end` or `start..=end`. In `a[i..]` the end is left out, which
    // only a slice allows, so `index` takes that `..` itself.
    fn range(&mut self) -> Result<Expr, ParseError> {
        let start = self.or()?;
        let next = self.tokens.get(self.pos + 1).map(|t| &t.token);
        let inclusive = match self.peek() {
            Token::DotDot if next != Some(&Token::RBracket) => false,
            Token::DotDotEq => true,
            _ => return Ok(start),
        };
        self.advance();
        // In `for i in 0.. {}` the body would otherwise be taken for the end.
        if self.peek() == &Token::LBrace {
            return Err(ParseErrorKind::Expected {
                what: "end of range",
                found: Token::LBrace,
            }
            .at(self.peek_pos()));
        }
        let end = self.or()?;
        let pos = start.pos;
        Ok(ExprKind::Range {
            start: Box::new(start),
            end: Box::new(end),
            inclusive,
        }
        .at(pos))
    }

    fn or(&mut self) -> Result<Expr, ParseError> {
        let left = self.and()?;
        let mut rest = Vec::new();
        while self.peek() == &Token::OrOr && !self.let_after_operator() {
            let pos = self.peek_pos();
            self.advance();
            rest.push((LogicalOp::Or, pos, self.and()?));
            if self.peek() == &Token::AndAnd && self.let_after_operator() {
                self.errors.push(ParseErrorKind::OrWithLet.at(pos));
            }
        }
        Ok(logical_node(left, rest))
    }

    // Whether `let` after the next token starts a condition of `if`, before
    // which the expression ends.
    fn let_after_operator(&self) -> bool {
        let next = self.tokens.get(self.pos + 1).map(|next| &next.token);
        self.let_conditions && !self.struct_literals && next == Some(&Token::Let)
    }

    fn and(&mut self) -> Result<Expr, ParseError> {
        let left = self.comparison()?;
        let mut rest = Vec::new();
        while self.peek() == &Token::AndAnd && !self.let_after_operator() {
            let pos = self.peek_pos();
            self.advance();
            rest.push((LogicalOp::And, pos, self.comparison()?));
        }
        Ok(logical_node(left, rest))
    }

    fn comparison(&mut self) -> Result<Expr, ParseError> {
        let left = self.bitwise(0)?;
        let op = match self.peek() {
            Token::EqEq => BinaryOp::Eq,
            Token::NotEq => BinaryOp::Ne,
            Token::Lt => BinaryOp::Lt,
            Token::LtEq => BinaryOp::Le,
            Token::Gt => BinaryOp::Gt,
            Token::GtEq => BinaryOp::Ge,
            _ => return Ok(left),
        };
        let pos = self.peek_pos();
        self.advance();
        let rest = vec![(op, pos, self.bitwise(0)?)];
        Ok(binary_node(left, rest))
    }

    // The operators on bits, from `|` at level 0 through `^` and `&` to the
    // shifts at level 3, which bind the tightest.
    fn bitwise(&mut self, level: usize) -> Result<Expr, ParseError> {
        if level > 3 {
            return self.additive();
        }
        let starts_stmt = self.pos == self.stmt_start;
        let left = self.bitwise(level + 1)?;
        // In `if c { } &a[0]` and `if c { } |x| x` the statement ends at `}`.
        if starts_stmt && is_block_like(&left) {
            return Ok(left);
        }
        let mut rest = Vec::new();
        loop {
            let op = match (level, self.peek()) {
                (0, Token::Pipe) => BinaryOp::BitOr,
                (1, Token::Caret) => BinaryOp::BitXor,
                (2, Token::Amp) => BinaryOp::BitAnd,
                (3, Token::Shl) => BinaryOp::Shl,
                (3, Token::Gt) if self.shr_ahead() => BinaryOp::Shr,
                _ => break,
            };
            let pos = self.peek_pos();
            if op == BinaryOp::Shr {
                self.advance();
            }
            self.advance();
            rest.push((op, pos, self.bitwise(level + 1)?));
        }
        Ok(binary_node(left, rest))
    }

    // Whether the next `>` is the first half of `>>`.
    fn shr_ahead(&self) -> bool {
        let mut second = self.peek_pos();
        second.col += 1;
        (self.tokens.get(self.pos + 1)).is_some_and(|t| t.token == Token::Gt && t.pos == second)
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let left = self.term()?;
        let mut rest = Vec::new();
        loop {
            let op = match self.peek() {
                Token::Plus => BinaryOp::Add,
                Token::Minus => BinaryOp::Sub,
                _ => break,
            };
            let pos = self.peek_pos();
            self.advance();
            rest.push((op, pos, self.term()?));
        }
        Ok(binary_node(left, rest))
    }

    fn term(&mut self) -> Result<Expr, ParseError> {
        let starts_stmt = self.pos == self.stmt_start;
        let left = self.unary()?;
        let mut rest = Vec::new();
        loop {
            let op = match self.peek() {
                // In `if c { } *r = 1;` the statement ends at `}`, as nothing
                // can be assigned to a product.
                Token::Star
                    if starts_stmt
                        && rest.is_empty()
                        && is_block_like(&left)
                        && self.assignment_ahead() =>
                {
                    break;
                }
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                Token::Percent => BinaryOp::Rem,
                _ => break,
            };
            let pos = self.peek_pos();
            self.advance();
            rest.push((op, pos, self.unary()?));
        }
        Ok(binary_node(left, rest))
    }

    // Whether the rest of the statement assigns, other than inside brackets.
    fn assignment_ahead(&self) -> bool {
        let mut depth = 0;
        for located in &self.tokens[self.pos..] {
            match &located.token {
                Token::LParen | Token::LBrace | Token::LBracket => depth += 1,
                Token::RParen | Token::RBrace | Token::RBracket if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                Token::Semicolon | Token::RParen | Token::RBrace | Token::RBracket => return false,
                token if assignment_op(token).is_some() => return true,
                _ => {}
            }
        }
        false
    }

    // All recursion in expressions passes through here, so one counter limits it.
    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.nested(Self::prefixed)
    }

    fn prefixed(&mut self) -> Result<Expr, ParseError> {
        let pos = self.peek_pos();
        if self.peek() == &Token::Star {
            self.advance();
            let operand = self.unary()?;
            return Ok(ExprKind::Deref(Box::new(operand)).at(pos));
        }
        if self.peek() == &Token::Amp {
            self.advance();
            let mutable = self.mutable();
            let target = Box::new(self.unary()?);
            return Ok(ExprKind::Ref { target, mutable }.at(pos));
        }
        let flips = self.peek() == &Token::Tilde;
        if flips || self.peek() == &Token::Bang {
            self.advance();
            let operand = self.unary()?;
            return Ok(ExprKind::Unary {
                op: if flips { UnaryOp::Flip } else { UnaryOp::Not },
                operand: Box::new(operand),
            }
            .at(pos));
        }
        if self.peek() == &Token::Minus {
            self.advance();
            if let &Token::Int(n) = self.peek()
                && n == i64::MIN.unsigned_abs()
            {
                self.advance();
                return Ok(ExprKind::Int(i64::MIN).at(pos));
            }
            let operand = self.unary()?;
            return Ok(ExprKind::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(operand),
            }
            .at(pos));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, ParseError> {
        // `if c { }` followed by `[1]` on the next line is two expressions, as
        // in a statement. Parentheses allow indexing: `(if c { a } else { b })[0]`.
        let block_like = matches!(
            self.peek(),
            Token::LBrace | Token::If | Token::While | Token::Loop | Token::For
        );
        let target = self.primary()?;
        if block_like {
            return Ok(target);
        }
        self.steps(target)
    }

    // The indexes, fields, methods and calls after `target`. Each call
    // nests what comes before it, so a chain of calls such as `f()()()` is
    // as deep as it is long.
    fn steps(&mut self, target: Expr) -> Result<Expr, ParseError> {
        let mut path = Vec::new();
        loop {
            match self.peek() {
                Token::LParen => {
                    let pos = self.peek_pos();
                    self.advance();
                    let args =
                        self.with_struct_literals(true, |p| p.list(Token::RParen, Self::expr))?;
                    let callee = with_path(target, path);
                    let pos = match callee.kind {
                        ExprKind::Var(_) => callee.pos,
                        _ => pos,
                    };
                    let call = ExprKind::Call {
                        callee: Box::new(callee),
                        args,
                    };
                    return self.nested(|p| p.steps(call.at(pos)));
                }
                Token::Question => {
                    let pos = self.peek_pos();
                    if !self.in_fn {
                        return Err(ParseErrorKind::TryOutsideFn.at(pos));
                    }
                    self.advance();
                    let operand = Box::new(with_path(target, path));
                    return self.nested(|p| p.steps(ExprKind::Try(operand).at(pos)));
                }
                Token::LBracket => {
                    let pos = self.peek_pos();
                    self.advance();
                    path.push((pos, self.with_struct_literals(true, Self::index)?));
                    self.expect(Token::RBracket, "']'")?;
                }
                Token::Dot => {
                    self.advance();
                    let pos = self.peek_pos();
                    // `t.0` is the first item of the tuple `t`.
                    let name = match self.peek() {
                        Token::Int(n) => {
                            let n = n.to_string();
                            self.advance();
                            n
                        }
                        _ => self.ident("field name after '.'")?,
                    };
                    let step = if self.peek() == &Token::LParen {
                        self.advance();
                        let args =
                            self.with_struct_literals(true, |p| p.list(Token::RParen, Self::expr))?;
                        Access::Method { name, args }
                    } else {
                        Access::Field(name)
                    };
                    path.push((pos, step));
                }
                _ => return Ok(with_path(target, path)),
            }
        }
    }

    fn index(&mut self) -> Result<Access, ParseError> {
        let start = match self.peek() {
            Token::DotDot => None,
            _ => {
                let index = self.expr()?;
                // A range in brackets, as in `a[1..3]`, is an index too.
                if self.peek() != &Token::DotDot || matches!(index.kind, ExprKind::Range { .. }) {
                    return Ok(Access::Index(index));
                }
                Some(index)
            }
        };
        self.advance();
        let end = match self.peek() {
            Token::RBracket => None,
            _ => Some(self.or()?),
        };
        Ok(Access::Slice { start, end })
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        let pos = self.peek_pos();
        match self.advance() {
            Token::Int(n) => {
                let value =
                    i64::try_from(n).map_err(|_| ParseErrorKind::IntegerTooLarge.at(pos))?;
                Ok(ExprKind::Int(value).at(pos))
            }
            Token::Float(x) => Ok(ExprKind::Float(x).at(pos)),
            Token::Str(s) => Ok(ExprKind::Str(s).at(pos)),
            Token::Interp(pieces) => {
                let parts = pieces.into_iter().map(|piece| match piece {
                    Piece::Text(s) => Ok(ExprKind::Str(s).at(pos)),
                    Piece::Code(tokens) => self.interpolated(tokens),
                });
                Ok(ExprKind::Interp(parts.collect::<Result<_, _>>()?).at(pos))
            }
            Token::Char(c) => Ok(ExprKind::Char(c).at(pos)),
            Token::True => Ok(ExprKind::Bool(true).at(pos)),
            Token::False => Ok(ExprKind::Bool(false).at(pos)),
            Token::SelfType => {
                let name = self.self_name(pos)?;
                // Only a struct has literals.
                let declared = matches!(self.self_type, Some(Type::Named(..)));
                let what = if declared {
                    "'::' or '{' after 'Self'"
                } else {
                    "'::' after 'Self'"
                };
                if self.peek() != &Token::ColonColon && !(declared && self.peek() == &Token::LBrace)
                {
                    return Err(ParseErrorKind::Expected {
                        what,
                        found: self.peek().clone(),
                    }
                    .at(self.peek_pos()));
                }
                self.named(name, pos)
            }
            Token::Ident(name) => {
                let named = self.named(name.clone(), pos)?;
                self.check_module(&name, pos)?;
                Ok(named)
            }
            Token::LBrace => Ok(ExprKind::Block(self.block()?).at(pos)),
            Token::LBracket => self.with_struct_literals(true, |p| p.array_or_map(pos)),
            Token::If => self.if_expr(pos),
            Token::While => self.while_expr(pos),
            Token::Loop => Ok(ExprKind::Loop(self.loop_body()?).at(pos)),
            Token::For => self.for_expr(pos),
            Token::Match => self.match_expr(pos),
            Token::Pipe => {
                let params = self.list(Token::Pipe, Self::closure_param)?;
                self.closure(params, pos)
            }
            Token::OrOr => self.closure(Vec::new(), pos),
            Token::Return if self.in_fn => Ok(ExprKind::Return(self.passed_value()?).at(pos)),
            Token::Return => Err(ParseErrorKind::ReturnOutsideFn.at(pos)),
            Token::SelfValue if self.in_method => Ok(ExprKind::Var("self".to_string()).at(pos)),
            Token::SelfValue => Err(ParseErrorKind::SelfOutsideMethod.at(pos)),
            Token::Break if self.in_loop => Ok(ExprKind::Break(self.passed_value()?).at(pos)),
            Token::Break => Err(ParseErrorKind::BreakOutsideLoop.at(pos)),
            Token::Continue if self.in_loop => Ok(ExprKind::Continue.at(pos)),
            Token::Continue => Err(ParseErrorKind::ContinueOutsideLoop.at(pos)),
            Token::LParen => self.with_struct_literals(true, |p| {
                let first = p.expr()?;
                p.tuple(first, Self::expr, |items| ExprKind::Tuple(items).at(pos))
            }),
            other => Err(ParseErrorKind::Expected {
                what: "expression",
                found: other,
            }
            .at(pos)),
        }
    }

    // `x: value`, or just `x` for `x: x`.
    fn field_value(&mut self) -> Result<(String, Pos, Expr), ParseError> {
        let pos = self.peek_pos();
        let name = self.ident("field name")?;
        if self.peek() != &Token::Colon {
            let value = ExprKind::Var(self.value_name(name.clone())).at(pos);
            return Ok((name, pos, value));
        }
        self.advance();
        Ok((name, pos, self.expr()?))
    }

    // The fields of a struct literal after its `{`, and the value after
    // `..` that gives the rest of them, which comes last without a comma
    // after it.
    fn struct_fields(&mut self) -> Result<StructFields, ParseError> {
        let mut fields = Vec::new();
        loop {
            match self.peek() {
                Token::RBrace => break,
                Token::DotDot => {
                    self.advance();
                    let base = self.expr()?;
                    self.expect(Token::RBrace, "'}'")?;
                    return Ok((fields, Some(Box::new(base))));
                }
                _ => fields.push(self.field_value()?),
            }
            if self.peek() != &Token::Comma {
                break;
            }
            self.advance();
        }
        self.expect(Token::RBrace, "',' or '}'")?;
        Ok((fields, None))
    }

    fn if_expr(&mut self, pos: Pos) -> Result<Expr, ParseError> {
        let (conditions, then_branch) = self.in_scope(None, |p| {
            let conditions = p.conditions()?;
            p.expect(Token::LBrace, "'{'")?;
            Ok((conditions, p.block()?))
        })?;
        let else_branch = if self.peek() == &Token::Else {
            self.advance();
            let pos = self.peek_pos();
            let branch = match self.advance() {
                Token::LBrace => ExprKind::Block(self.block()?).at(pos),
                Token::If => self.if_expr(pos)?,
                other => {
                    return Err(ParseErrorKind::Expected {
                        what: "'{' or 'if' after 'else'",
                        found: other,
                    }
                    .at(pos));
                }
            };
            Some(Box::new(branch))
        } else {
            None
        };
        let kind = match plain(conditions) {
            Ok(cond) => ExprKind::If {
                cond: Box::new(cond),
                then_branch,
                else_branch,
            },
            Err(conditions) => ExprKind::IfLet {
                conditions,
                then_branch,
                else_branch,
            },
        };
        Ok(kind.at(pos))
    }

    fn while_expr(&mut self, pos: Pos) -> Result<Expr, ParseError> {
        let (conditions, body) = self.in_scope(None, |p| Ok((p.conditions()?, p.loop_body()?)))?;
        let kind = match plain(conditions) {
            Ok(cond) => ExprKind::While {
                cond: Box::new(cond),
                body,
            },
            Err(conditions) => ExprKind::WhileLet { conditions, body },
        };
        Ok(kind.at(pos))
    }

    // Parses with the variables of `pattern` in scope.
    fn in_scope<T>(
        &mut self,
        pattern: Option<&Pattern>,
        parse: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        let outer = self.names.len();
        if let Some(pattern) = pattern {
            self.bind(pattern);
        }
        let result = parse(self);
        self.names.truncate(outer);
        result
    }

    // The conditions of `if` or `while`, joined with `&&`. The variables of
    // each `let` are in scope from the next one on. Without `let` it is one
    // expression of any kind, as `&&` and `||` are parts of it.
    fn conditions(&mut self) -> Result<Vec<Condition>, ParseError> {
        self.with_struct_literals(false, |p| {
            p.let_conditions = true;
            let mut conditions = Vec::new();
            let mut has_let = false;
            loop {
                if p.peek() == &Token::Let {
                    p.advance();
                    let pattern = p.pattern()?;
                    p.expect(Token::Eq, "'='")?;
                    let value = p.comparison()?;
                    p.bind(&pattern);
                    conditions.push(Condition::Let(pattern, value));
                    has_let = true;
                } else if has_let {
                    conditions.push(Condition::Expr(p.comparison()?));
                } else {
                    conditions.push(Condition::Expr(p.expr()?));
                }
                match p.peek() {
                    Token::AndAnd => {}
                    Token::OrOr => {
                        let error = ParseErrorKind::OrWithLet.at(p.peek_pos());
                        p.errors.push(error);
                    }
                    _ => return Ok(conditions),
                }
                p.advance();
            }
        })
    }

    // `for (i, x) in a { body }` runs as `for item in a { let (i, x) = item;
    // body }`, where no program can name `item`. A name alone needs no `let`.
    fn for_expr(&mut self, pos: Pos) -> Result<Expr, ParseError> {
        let var_pos = self.peek_pos();
        let pattern = if self.peek() != &Token::Mut && self.name_ahead(&[Token::In]) {
            None
        } else {
            Some(self.pattern()?)
        };
        let var = match pattern {
            Some(_) => FOR_ITEM.to_string(),
            None => {
                let name = self.ident("variable name after 'for'")?;
                self.check_variable(&name, var_pos);
                name
            }
        };
        self.expect(Token::In, "'in'")?;
        let iter = Box::new(self.with_struct_literals(false, Self::expr)?);
        let outer = self.names.len();
        if pattern.is_none() {
            self.names.push(Name::Var(var.clone()));
        }
        let body = self.in_scope(pattern.as_ref(), Self::loop_body);
        self.names.truncate(outer);
        let mut body = body?;
        if let Some(pattern) = pattern {
            let value = ExprKind::Var(var.clone()).at(var_pos);
            let item = Stmt::LetPattern {
                pattern,
                ty: None,
                value,
                else_branch: None,
            };
            body.stmts.insert(0, item);
        }
        Ok(ExprKind::For {
            var,
            var_pos,
            iter,
            body,
        }
        .at(pos))
    }

    fn match_expr(&mut self, pos: Pos) -> Result<Expr, ParseError> {
        let scrutinee = self.with_struct_literals(false, Self::expr)?;
        self.expect(Token::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while self.peek() != &Token::RBrace {
            let pattern = self.pattern()?;
            let (guard, body) = self.in_scope(Some(&pattern), |p| {
                let guard = if p.peek() == &Token::If {
                    p.advance();
                    Some(p.with_struct_literals(false, Self::expr)?)
                } else {
                    None
                };
                p.expect(Token::FatArrow, "'=>'")?;
                // An arm is not a condition, even in `if match x { ... } {}`.
                Ok((guard, p.with_struct_literals(true, Self::expr)?))
            })?;
            // As in a block, an arm that ends with `}` needs no `,` after it.
            let braced = matches!(
                body.kind,
                ExprKind::Block(_)
                    | ExprKind::If { .. }
                    | ExprKind::IfLet { .. }
                    | ExprKind::While { .. }
                    | ExprKind::WhileLet { .. }
                    | ExprKind::Loop(_)
                    | ExprKind::For { .. }
                    | ExprKind::Match { .. }
            );
            arms.push(Arm {
                pattern,
                guard,
                body,
            });
            match self.peek() {
                Token::Comma => {
                    self.advance();
                }
                Token::RBrace => {}
                _ if braced => {}
                other => {
                    return Err(ParseErrorKind::Expected {
                        what: "',' or '}'",
                        found: other.clone(),
                    }
                    .at(self.peek_pos()));
                }
            }
        }
        self.advance();
        Ok(ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        }
        .at(pos))
    }

    fn pattern(&mut self) -> Result<Pattern, ParseError> {
        let first = self.nested(Self::alternative)?;
        if self.peek() != &Token::Pipe {
            return Ok(first);
        }
        let pos = first.pos;
        let mut alternatives = vec![first];
        while self.peek() == &Token::Pipe {
            self.advance();
            alternatives.push(self.nested(Self::alternative)?);
        }
        Ok(Pattern {
            kind: PatternKind::Or(alternatives),
            pos,
        })
    }

    // A pattern with `|` only inside the fields of a variant.
    fn alternative(&mut self) -> Result<Pattern, ParseError> {
        let pos = self.peek_pos();
        // A type can have the name of a constant, as in `A { x }` and `A::B`,
        // and a constant before `@` is an error, reported where names are
        // bound.
        let next = self.tokens.get(self.pos + 1).map(|next| &next.token);
        let constant = self.constant_ahead()
            && !matches!(next, Some(Token::LBrace | Token::ColonColon | Token::At));
        if constant
            || matches!(
                self.peek(),
                Token::Int(_)
                    | Token::Float(_)
                    | Token::Char(_)
                    | Token::Minus
                    | Token::DotDot
                    | Token::DotDotEq
            )
        {
            let kind = self.value_pattern()?;
            return Ok(Pattern { kind, pos });
        }
        let kind = match self.advance() {
            Token::Str(s) => PatternKind::Str(s),
            Token::True => PatternKind::Bool(true),
            Token::False => PatternKind::Bool(false),
            Token::SelfType if self.peek() == &Token::ColonColon => {
                let name = self.self_name(pos)?;
                self.variant_pattern(name)?
            }
            // A built-in type has no fields.
            Token::SelfType
                if self.peek() == &Token::LBrace
                    && matches!(self.self_type, None | Some(Type::Named(..))) =>
            {
                let name = self.self_name(pos)?;
                self.struct_pattern(name)?
            }
            Token::Ident(name) if self.peek() == &Token::LBrace => {
                let name = self.type_name(name);
                self.struct_pattern(name)?
            }
            Token::Ident(name) if self.peek() == &Token::ColonColon => {
                let own = self.type_name(name.clone());
                let pattern = self.variant_pattern(own)?;
                self.check_module(&name, pos)?;
                pattern
            }
            Token::Ident(name) if let Some(variant) = long_name(&name) => {
                self.variant_fields(variant.to_string())?
            }
            Token::Ident(name) if !name.contains("::") => {
                self.check_variable(&name, pos);
                let kind = binding_kind(name);
                self.subpattern(kind)?
            }
            Token::Mut => {
                let kind = self.mut_binding()?;
                self.subpattern(kind)?
            }
            Token::LParen => {
                let first = self.pattern()?;
                return self.tuple(first, Self::pattern, |items| Pattern {
                    kind: PatternKind::Tuple(items),
                    pos,
                });
            }
            other => {
                return Err(ParseErrorKind::Expected {
                    what: "pattern",
                    found: other,
                }
                .at(pos));
            }
        };
        Ok(Pattern { kind, pos })
    }

    // `::A`, `::A(x, _)` or `::A { x, .. }` after the name of an enum in a
    // pattern.
    fn variant_pattern(&mut self, name: String) -> Result<PatternKind, ParseError> {
        self.advance();
        let variant = self.ident("variant name after '::'")?;
        if self.peek() == &Token::LBrace {
            return self.struct_pattern(qualified_name(&name, &variant));
        }
        self.variant_fields(qualified_name(&name, &variant))
    }

    // `(x, _)` after the variant `name` in a pattern, if it is there.
    fn variant_fields(&mut self, name: String) -> Result<PatternKind, ParseError> {
        let fields = if self.peek() == &Token::LParen {
            self.advance();
            self.list(Token::RParen, Self::pattern)?
        } else {
            Vec::new()
        };
        Ok(PatternKind::Variant { name, fields })
    }

    // `{ x, y: 0, .. }` after the name of a struct in a pattern. `..` comes
    // last without a comma after it, as in a struct literal.
    fn struct_pattern(&mut self, name: String) -> Result<PatternKind, ParseError> {
        self.advance();
        let mut fields = Vec::new();
        let mut rest = false;
        loop {
            match self.peek() {
                Token::RBrace => break,
                Token::DotDot => {
                    self.advance();
                    rest = true;
                    break;
                }
                _ => fields.push(self.field_pattern()?),
            }
            if self.peek() != &Token::Comma {
                break;
            }
            self.advance();
        }
        let what = if rest { "'}'" } else { "',' or '}'" };
        self.expect(Token::RBrace, what)?;
        Ok(PatternKind::Struct { name, fields, rest })
    }

    fn field_pattern(&mut self) -> Result<(String, Pos, Pattern), ParseError> {
        let pos = self.peek_pos();
        if self.peek() == &Token::Mut {
            self.advance();
            let kind = self.mut_binding()?;
            let PatternKind::Bind { name, .. } = &kind else {
                unreachable!("mut_binding gives a binding");
            };
            return Ok((name.clone(), pos, Pattern { kind, pos }));
        }
        let name = self.ident("field name")?;
        if self.peek() != &Token::Colon {
            self.check_variable(&name, pos);
            let kind = binding_kind(name.clone());
            return Ok((name, pos, Pattern { kind, pos }));
        }
        self.advance();
        Ok((name, pos, self.pattern()?))
    }

    // `@ pattern` after a name that `kind` binds, if there is one. The
    // pattern in `x @ 1 | 2` is only `1`; `x @ (1 | 2)` binds both.
    fn subpattern(&mut self, kind: PatternKind) -> Result<PatternKind, ParseError> {
        match kind {
            PatternKind::Bind {
                name,
                mutable,
                subpattern: None,
            } if self.peek() == &Token::At => {
                self.advance();
                let subpattern = Some(Box::new(self.nested(Self::alternative)?));
                Ok(PatternKind::Bind {
                    name,
                    mutable,
                    subpattern,
                })
            }
            kind => Ok(kind),
        }
    }

    // The name after `mut` in a pattern, which `_` cannot be.
    fn mut_binding(&mut self) -> Result<PatternKind, ParseError> {
        let pos = self.peek_pos();
        let name = self.ident("variable name after 'mut'")?;
        if name == "_" {
            return Err(ParseErrorKind::Expected {
                what: "variable name after 'mut'",
                found: Token::Ident(name),
            }
            .at(pos));
        }
        self.check_variable(&name, pos);
        Ok(PatternKind::Bind {
            name,
            mutable: true,
            subpattern: None,
        })
    }

    // An int, a character or a constant, or a range of them: `a..=b`, `a..b`,
    // `a..`, `..=b` or `..b`.
    fn value_pattern(&mut self) -> Result<PatternKind, ParseError> {
        let pos = self.peek_pos();
        let start = match self.peek() {
            Token::DotDot | Token::DotDotEq => None,
            _ => Some(self.pattern_value()?),
        };
        let inclusive = match self.peek() {
            Token::DotDot => false,
            Token::DotDotEq => true,
            _ => {
                let value = start.expect("a pattern without '..' has a start");
                return Ok(match value.kind {
                    ExprKind::Int(n) => PatternKind::Int(n),
                    ExprKind::Char(c) => PatternKind::Char(c),
                    _ => PatternKind::Const(value),
                });
            }
        };
        self.advance();
        let end = match self.peek() {
            Token::Int(_) | Token::Float(_) | Token::Char(_) | Token::Minus => {
                Some(self.pattern_value()?)
            }
            _ if self.constant_ahead() => Some(self.pattern_value()?),
            _ if start.is_some() && !inclusive => None,
            _ => {
                let end_pos = self.peek_pos();
                return Err(ParseErrorKind::Expected {
                    what: "end of range",
                    found: self.advance(),
                }
                .at(end_pos));
            }
        };
        let char = |end: &Option<Box<Expr>>, open| match end.as_ref().map(|end| &end.kind) {
            Some(ExprKind::Char(c)) => Some(*c),
            Some(_) => None,
            None => Some(open),
        };
        if let (Some(first), Some(last)) = (char(&start, '\0'), char(&end, char::MAX)) {
            let last = if inclusive || end.is_none() {
                Some(last)
            } else {
                ('\0'..last).next_back()
            };
            return match last {
                Some(last) if first <= last => Ok(PatternKind::CharRange(first, last)),
                _ => Err(ParseErrorKind::EmptyRange.at(pos)),
            };
        }
        let int = |end: &Option<Box<Expr>>, open| match end.as_ref().map(|end| &end.kind) {
            Some(ExprKind::Int(n)) => Some(*n),
            Some(_) => None,
            None => Some(open),
        };
        let (Some(least), Some(greatest)) = (int(&start, i64::MIN), int(&end, i64::MAX)) else {
            return Ok(PatternKind::ConstRange {
                start,
                end,
                inclusive,
            });
        };
        let greatest = if inclusive || end.is_none() {
            Some(greatest)
        } else {
            greatest.checked_sub(1)
        };
        match greatest {
            Some(greatest) if least <= greatest => Ok(PatternKind::Range(least, greatest)),
            _ => Err(ParseErrorKind::EmptyRange.at(pos)),
        }
    }

    // Whether a constant comes next in a pattern. A name that a module does
    // not give, as `geo::HIDDEN`, is already reported, so it counts as one.
    fn constant_ahead(&self) -> bool {
        let Token::Ident(name) = self.peek() else {
            return false;
        };
        let known = |entry: &Name| match entry {
            Name::Const(other, _) | Name::Fn(other, _) | Name::Type(other, _) => other == name,
            _ => false,
        };
        self.is_constant(name) || name.contains("::") && !self.names.iter().any(known)
    }

    // An int, a character or the name of a constant in a pattern.
    fn pattern_value(&mut self) -> Result<Box<Expr>, ParseError> {
        let pos = self.peek_pos();
        let kind = if self.constant_ahead() {
            let name = self.any_ident("constant name")?;
            ExprKind::Var(self.value_name(name))
        } else if let &Token::Char(c) = self.peek() {
            self.advance();
            ExprKind::Char(c)
        } else {
            ExprKind::Int(self.pattern_int()?)
        };
        Ok(Box::new(kind.at(pos)))
    }

    // An int in a pattern, with an optional `-` before it.
    fn pattern_int(&mut self) -> Result<i64, ParseError> {
        let negative = self.peek() == &Token::Minus;
        if negative {
            self.advance();
        }
        let pos = self.peek_pos();
        match self.advance() {
            Token::Int(n) if negative => 0i64
                .checked_sub_unsigned(n)
                .ok_or(ParseErrorKind::IntegerTooLarge.at(pos)),
            Token::Int(n) => i64::try_from(n).map_err(|_| ParseErrorKind::IntegerTooLarge.at(pos)),
            Token::Float(_) => Err(ParseErrorKind::FloatPattern.at(pos)),
            other => Err(ParseErrorKind::Expected {
                what: "integer after '-'",
                found: other,
            }
            .at(pos)),
        }
    }

    fn loop_body(&mut self) -> Result<Block, ParseError> {
        self.expect(Token::LBrace, "'{'")?;
        let outer = self.in_loop;
        self.in_loop = true;
        let body = self.block();
        self.in_loop = outer;
        body
    }

    // The body of a closure is a function of its own, so `return` leaves the
    // closure, and `break` cannot leave a loop around it.
    fn closure(&mut self, params: Vec<Param>, pos: Pos) -> Result<Expr, ParseError> {
        let ret = if self.peek() == &Token::Arrow {
            self.advance();
            Some(self.ty()?)
        } else {
            None
        };
        let (in_fn, in_loop) = (self.in_fn, self.in_loop);
        self.in_fn = true;
        self.in_loop = false;
        let outer = self.names.len();
        (self.names).extend(params.iter().map(|p| Name::Var(p.name.clone())));
        let body = self.nested(|p| match ret {
            Some(_) => {
                let pos = p.peek_pos();
                p.expect(Token::LBrace, "'{'")?;
                Ok(ExprKind::Block(p.block()?).at(pos))
            }
            None => p.expr(),
        });
        self.names.truncate(outer);
        self.in_fn = in_fn;
        self.in_loop = in_loop;
        let body = Box::new(body?);
        Ok(ExprKind::Closure { params, ret, body }.at(pos))
    }

    // The value after `return` or `break`, if there is one.
    fn passed_value(&mut self) -> Result<Option<Box<Expr>>, ParseError> {
        match self.peek() {
            Token::Semicolon
            | Token::Comma
            | Token::RParen
            | Token::RBracket
            | Token::RBrace
            | Token::Eof => Ok(None),
            // The body in `for i in 0..break {}`.
            Token::LBrace if !self.struct_literals => Ok(None),
            _ => Ok(Some(Box::new(self.expr()?))),
        }
    }

    // `[1, 2]`, or `["a": 1, "b": 2]` and `[:]` for a map. The first item
    // tells which, and the others follow it.
    fn array_or_map(&mut self, pos: Pos) -> Result<Expr, ParseError> {
        if self.peek() == &Token::Colon {
            self.advance();
            self.expect(Token::RBracket, "']'")?;
            return Ok(ExprKind::Map(Vec::new()).at(pos));
        }
        let mut map = None;
        let items = self.list(Token::RBracket, |p| {
            let key = p.expr()?;
            let is_map = *map.get_or_insert(p.peek() == &Token::Colon);
            if !is_map {
                return Ok((key, None));
            }
            p.expect(Token::Colon, "':'")?;
            Ok((key, Some(p.expr()?)))
        })?;
        let kind = if map == Some(true) {
            let entries = items
                .into_iter()
                .map(|(key, value)| (key, value.expect("a map entry has a value")));
            ExprKind::Map(entries.collect())
        } else {
            ExprKind::Array(items.into_iter().map(|(item, _)| item).collect())
        };
        Ok(kind.at(pos))
    }

    // Parses items separated by commas up to `close`, the opening bracket
    // already consumed. A comma may follow the last item.
    fn list<T>(
        &mut self,
        close: Token,
        mut item: impl FnMut(&mut Self) -> Result<T, ParseError>,
    ) -> Result<Vec<T>, ParseError> {
        let mut items = Vec::new();
        if self.peek() == &close {
            self.advance();
            return Ok(items);
        }
        loop {
            items.push(item(self)?);
            let pos = self.peek_pos();
            match self.advance() {
                Token::Comma if self.peek() == &close => {
                    self.advance();
                    return Ok(items);
                }
                Token::Comma => {}
                token if token == close => return Ok(items),
                other => {
                    let what = match close {
                        Token::RBracket => "',' or ']'",
                        Token::RBrace => "',' or '}'",
                        Token::Gt => "',' or '>'",
                        Token::Pipe => "',' or '|'",
                        _ => "',' or ')'",
                    };
                    return Err(ParseErrorKind::Expected { what, found: other }.at(pos));
                }
            }
        }
    }

    // A variable, a function such as `P::new`, a variant such as `E::A`, or
    // a literal of a struct or a variant with named fields, such as
    // `P { x: 1 }` or `E::A { x: 1 }`, starting with `name`.
    fn named(&mut self, name: String, pos: Pos) -> Result<Expr, ParseError> {
        let literal = |p: &Self, at: usize| {
            p.struct_literals && p.tokens.get(at).is_some_and(|t| t.token == Token::LBrace)
        };
        let name = if self.peek() == &Token::ColonColon {
            self.advance();
            let item = self.ident("name after '::'")?;
            qualified_name(&self.type_name(name), &item)
        } else if literal(self, self.pos) {
            self.type_name(name)
        } else {
            self.value_name(name)
        };
        if literal(self, self.pos) {
            self.advance();
            let (fields, base) = self.struct_fields()?;
            Ok(ExprKind::Struct { name, fields, base }.at(pos))
        } else {
            Ok(ExprKind::Var(name).at(pos))
        }
    }

    fn self_type(&self, pos: Pos) -> Result<Type, ParseError> {
        (self.self_type.clone()).ok_or(ParseErrorKind::SelfTypeOutsideImpl.at(pos))
    }

    // The name of the type that `Self` stands for, as in `Self::new()`.
    fn self_name(&self, pos: Pos) -> Result<String, ParseError> {
        let ty = self.self_type(pos)?;
        // In a trait it is a type parameter.
        let name = ty.impl_name().ok_or(ParseErrorKind::SelfInTrait.at(pos))?;
        Ok(name.to_string())
    }

    fn with_struct_literals<T>(
        &mut self,
        allowed: bool,
        parse: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        let outer = (self.struct_literals, self.let_conditions);
        (self.struct_literals, self.let_conditions) = (allowed, false);
        let result = parse(self);
        (self.struct_literals, self.let_conditions) = outer;
        result
    }

    // What stands in parentheses from `first` up to `)`: `first` alone, as
    // in `(x)`, or a tuple of it and the items after it. A comma may follow
    // the last item, and after the only one, as in `(x,)`, makes a tuple.
    fn tuple<T>(
        &mut self,
        first: T,
        mut item: impl FnMut(&mut Self) -> Result<T, ParseError>,
        tuple: impl FnOnce(Vec<T>) -> T,
    ) -> Result<T, ParseError> {
        if self.peek() != &Token::Comma {
            self.expect(Token::RParen, "',' or ')'")?;
            return Ok(first);
        }
        let mut items = vec![first];
        while self.peek() == &Token::Comma {
            self.advance();
            if self.peek() == &Token::RParen {
                break;
            }
            items.push(item(self)?);
        }
        self.expect(Token::RParen, "',' or ')'")?;
        Ok(tuple(items))
    }

    fn nested<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        if self.depth == MAX_DEPTH {
            return Err(ParseErrorKind::TooDeep.at(self.peek_pos()));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    // Parses the tokens of `{expr}` in a string in place of the rest of the
    // program, which then goes on after the string.
    fn interpolated(&mut self, tokens: Vec<Located>) -> Result<Expr, ParseError> {
        let outer = mem::replace(&mut self.tokens, tokens);
        let pos = mem::replace(&mut self.pos, 0);
        let struct_literals = mem::replace(&mut self.struct_literals, true);
        let expr = self.expr();
        let result = expr.and_then(|mut expr| {
            let pos = self.peek_pos();
            if self.peek() == &Token::Colon {
                return Err(ParseErrorKind::NotAFormat.at(pos));
            }
            if let &Token::Format(format) = self.peek() {
                self.advance();
                let value = Box::new(expr);
                expr = ExprKind::Formatted { value, format }.at(pos);
            }
            self.expect(Token::RBrace, "'}' after the expression in the string")?;
            Ok(expr)
        });
        self.tokens = outer;
        self.pos = pos;
        self.struct_literals = struct_literals;
        result
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos].token
    }

    fn peek_pos(&self) -> Pos {
        self.tokens[self.pos].pos
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if token != Token::Eof {
            self.pos += 1;
        }
        token
    }

    fn expect(&mut self, expected: Token, what: &'static str) -> Result<(), ParseError> {
        let pos = self.peek_pos();
        match self.advance() {
            token if token == expected => Ok(()),
            other => Err(ParseErrorKind::Expected { what, found: other }.at(pos)),
        }
    }

    // A name that the program declares or uses here, so not `geo::Point`.
    fn ident(&mut self, what: &'static str) -> Result<String, ParseError> {
        if let Token::Ident(name) = self.peek()
            && name.contains("::")
        {
            let found = self.peek().clone();
            return Err(ParseErrorKind::Expected { what, found }.at(self.peek_pos()));
        }
        self.any_ident(what)
    }

    // A name that may be of a module, as `geo::Point`.
    fn path(&mut self, what: &'static str) -> Result<String, ParseError> {
        let pos = self.peek_pos();
        let name = self.any_ident(what)?;
        self.check_module(&name, pos)?;
        Ok(name)
    }

    // Reports `name` if `::` follows where only the name of a module, which
    // `join_paths` would have joined with the next one, could stand before it.
    fn check_module(&self, name: &str, pos: Pos) -> Result<(), ParseError> {
        if self.peek() == &Token::ColonColon && !name.contains("::") {
            return Err(ParseErrorKind::UnknownModule(name.to_string()).at(pos));
        }
        Ok(())
    }

    fn any_ident(&mut self, what: &'static str) -> Result<String, ParseError> {
        let pos = self.peek_pos();
        match self.advance() {
            Token::Ident(name) => Ok(name),
            other => Err(ParseErrorKind::Expected { what, found: other }.at(pos)),
        }
    }

    // Skips an optional `mut` and reports whether it was there.
    fn mutable(&mut self) -> bool {
        let mutable = self.peek() == &Token::Mut;
        if mutable {
            self.advance();
        }
        mutable
    }
}

// A chain is located at its last operator, which computes its value.
fn binary_node(left: Expr, rest: Vec<(BinaryOp, Pos, Expr)>) -> Expr {
    match rest.last() {
        Some(&(_, pos, _)) => ExprKind::Binary {
            left: Box::new(left),
            rest,
        }
        .at(pos),
        None => left,
    }
}

fn logical_node(left: Expr, rest: Vec<(LogicalOp, Pos, Expr)>) -> Expr {
    match rest.last() {
        Some(&(_, pos, _)) => ExprKind::Logical {
            left: Box::new(left),
            rest,
        }
        .at(pos),
        None => left,
    }
}

// Whether `expr` reads a field or an element of what a call returns, as in
// `f(a).r` and `p.x().r`.
fn calls_in(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Access { target, path } => is_call(target) || has_method(path),
        _ => false,
    }
}

// `target` followed by the steps of `path`, located at the last of them.
fn with_path(target: Expr, path: Vec<(Pos, Access)>) -> Expr {
    match path.last() {
        Some(&(pos, _)) => ExprKind::Access {
            target: Box::new(target),
            path,
        }
        .at(pos),
        None => target,
    }
}

// A declaration in a block is seen only there, in the whole block, so
// blocks can declare the same name. The parser gives each such declaration
// a name of its own, such as `helper#1`, which no program can write, and
// moves it to the top level, where the checker and the compiler find it;
// what follows the `#` is left out wherever the name is shown. A variable
// hides a function of its name, but not in a function declared in its
// scope, which cannot see variables around it.
//
// Each declaration outside of blocks also has such a name, as `helper#1@geo`
// in the module `geo`, so that no file finds it without `use`.
#[derive(Debug, Clone)]
enum Name {
    Var(String),
    Const(String, String),
    Fn(String, String),
    Type(String, String),
    // The start of the body of a function.
    Body,
}

// Whether other files can use `name` of `module`, which declares `declared`.
fn check_visible(declared: &[Declared], name: &str, module: &str) -> Result<(), ParseErrorKind> {
    let mut found = declared.iter().filter(|item| item.name == name).peekable();
    let (name, module) = (name.to_string(), module.to_string());
    if found.peek().is_none() {
        Err(ParseErrorKind::NotInModule { name, module })
    } else if !found.any(|item| item.is_pub) {
        Err(ParseErrorKind::PrivateInModule { name, module })
    } else {
        Ok(())
    }
}

// `tokens` with `geo::Point`, where `geo` is one of `modules`, as a single
// name, so that it can stand wherever `Point` can. Those before `start` stay.
fn join_paths(
    tokens: Vec<Located>,
    start: usize,
    modules: &HashMap<&str, &[Declared]>,
    errors: &mut Vec<ParseError>,
) -> Vec<Located> {
    let mut joined: Vec<Located> = Vec::with_capacity(tokens.len());
    let mut tokens = tokens.into_iter().enumerate().peekable();
    while let Some((i, mut located)) = tokens.next() {
        if let Token::Interp(pieces) = &mut located.token {
            for piece in pieces {
                if let Piece::Code(code) = piece {
                    *code = join_paths(mem::take(code), 0, modules, errors);
                }
            }
        }
        // `p.geo::x` and `E::geo::x` are not names of a module.
        let inside =
            (joined.last()).is_some_and(|t| matches!(t.token, Token::Dot | Token::ColonColon));
        if i >= start
            && !inside
            && let Token::Ident(module) = &located.token
            && let Some(declared) = modules.get(module.as_str())
            && let Some((_, colons)) = tokens.next_if(|(_, t)| t.token == Token::ColonColon)
        {
            let Some((_, item)) = tokens.next_if(|(_, t)| matches!(t.token, Token::Ident(_)))
            else {
                joined.extend([located, colons]);
                continue;
            };
            let Token::Ident(name) = item.token else {
                unreachable!("checked above");
            };
            let path = qualified_name(module, &name);
            if let Err(kind) = check_visible(declared, &name, module) {
                errors.push(kind.at(item.pos));
            }
            located.token = Token::Ident(path);
        }
        joined.push(located);
    }
    joined
}

// The name of the item in `for (i, x) in a`, which no program can write.
const FOR_ITEM: &str = "(item)";

fn binding_kind(name: String) -> PatternKind {
    if name == "_" {
        PatternKind::Wildcard
    } else {
        PatternKind::Bind {
            name,
            mutable: false,
            subpattern: None,
        }
    }
}

// The operator of `=`, which has none, or of `+=`, if `token` is one of these.
fn assignment_op(token: &Token) -> Option<Option<BinaryOp>> {
    Some(match token {
        Token::Eq => None,
        Token::PlusEq => Some(BinaryOp::Add),
        Token::MinusEq => Some(BinaryOp::Sub),
        Token::StarEq => Some(BinaryOp::Mul),
        Token::SlashEq => Some(BinaryOp::Div),
        Token::PercentEq => Some(BinaryOp::Rem),
        Token::AmpEq => Some(BinaryOp::BitAnd),
        Token::PipeEq => Some(BinaryOp::BitOr),
        Token::CaretEq => Some(BinaryOp::BitXor),
        Token::ShlEq => Some(BinaryOp::Shl),
        Token::ShrEq => Some(BinaryOp::Shr),
        _ => return None,
    })
}

// The assignment to `target` with the operator `token`, still without its
// value, for which `PART` stands.
fn assignment(
    target: Expr,
    op: Option<BinaryOp>,
    token: &Token,
    op_pos: Pos,
) -> Result<Expr, ParseError> {
    let value = Box::new(ExprKind::Var(PART.to_string()).at(op_pos));
    let op = op.map(|op| (op, op_pos));
    let through = |call: Expr, path, op, value| {
        let pos = call.pos;
        let call = Box::new(call);
        let kind = ExprKind::AssignThrough {
            call,
            path,
            op,
            value,
        };
        Ok(kind.at(pos))
    };
    let (var, deref, path) = match target.kind {
        // `*f(a) = v`, and `*f(a).r = v` through a reference in a field of
        // what the call returns.
        ExprKind::Deref(call) if is_call(&call) || calls_in(&call) => {
            return through(*call, Vec::new(), op, value);
        }
        ExprKind::Access { target, mut path } => {
            let method = path
                .iter()
                .rposition(|(_, step)| matches!(step, Access::Method { .. }));
            match method {
                Some(i) if i + 1 < path.len() => {
                    let rest = path.split_off(i + 1);
                    return through(with_path(*target, path), rest, op, value);
                }
                None if matches!(target.kind, ExprKind::Call { .. }) => {
                    return through(*target, path, op, value);
                }
                _ => (*target, false, path),
            }
        }
        // `*w.r = v` writes through the reference in `w.r`.
        ExprKind::Deref(target) => match *target {
            Expr {
                kind: ExprKind::Access { target, path },
                ..
            } => (*target, true, path),
            target => (target, true, Vec::new()),
        },
        _ => (target, false, Vec::new()),
    };
    let name = match var.kind {
        // `Point::new = f;` would change a function.
        ExprKind::Var(name) if !has_method(&path) && !name.contains("::") => name,
        _ => return Err(ParseErrorKind::Unexpected(token.clone()).at(op_pos)),
    };
    let kind = ExprKind::Assign {
        name,
        deref,
        path,
        op,
        value,
    };
    Ok(kind.at(var.pos))
}

// The value of an assignment.
fn assigned(assignment: &mut Expr) -> &mut Expr {
    match &mut assignment.kind {
        ExprKind::Assign { value, .. } | ExprKind::AssignThrough { value, .. } => value,
        _ => unreachable!("only an assignment has a value"),
    }
}

// The places in `(a, (b[i], _)) = v`, where `token` at `pos` is the `=`.
fn parts(items: Vec<Expr>, token: &Token, pos: Pos) -> Result<Target, ParseError> {
    let targets = items.into_iter().map(|item| match item.kind {
        ExprKind::Tuple(items) => parts(items, token, pos),
        ExprKind::Var(name) if name == "_" => Ok(Target::Skip),
        _ => Ok(Target::Place(Box::new(assignment(item, None, token, pos)?))),
    });
    Ok(Target::Tuple(targets.collect::<Result<_, _>>()?))
}

// Puts each `PART` where its part of `value` is, so that an error is there.
fn locate_parts(target: &mut Target, value: &Expr) {
    match target {
        Target::Skip => {}
        Target::Place(assignment) => assigned(assignment).pos = value.pos,
        Target::Tuple(items) => {
            let count = items.len();
            for (i, item) in items.iter_mut().enumerate() {
                locate_parts(item, part_of(value, i, count));
            }
        }
    }
}

// The expression that `conditions` are if they have no `let`.
fn plain(mut conditions: Vec<Condition>) -> Result<Expr, Vec<Condition>> {
    match conditions.pop() {
        Some(Condition::Expr(cond)) if conditions.is_empty() => Ok(cond),
        last => {
            conditions.extend(last);
            Err(conditions)
        }
    }
}

// An expression that ends with `}` and is a statement without `;`.
fn is_block_like(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Block(_)
            | ExprKind::If { .. }
            | ExprKind::IfLet { .. }
            | ExprKind::While { .. }
            | ExprKind::WhileLet { .. }
            | ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Match { .. }
    )
}

// Whether there is a test with `part` in its name, or a broken one.
pub fn has_test(tokens: &[Located], part: &str) -> bool {
    (0..tokens.len()).any(|i| {
        is_test(&tokens[i..])
            && match &tokens[i + 1].token {
                Token::Str(name) => name.contains(part),
                _ => true,
            }
    })
}

fn is_test(tokens: &[Located]) -> bool {
    matches!(
        tokens,
        [first, second, ..] if matches!(&first.token, Token::Ident(word) if word == "test")
            && matches!(second.token, Token::Str(_) | Token::Interp(_))
    )
}

// Updates the unclosed brackets `open` with the next token. A `}` also closes
// the unclosed `(` and `[` after its `{`; a bracket without a pair is ignored.
fn track_bracket(open: &mut Vec<Token>, token: &Token) {
    let pair = match token {
        Token::LParen | Token::LBrace | Token::LBracket => {
            open.push(token.clone());
            return;
        }
        Token::RBrace => open.iter().rposition(|t| *t == Token::LBrace),
        Token::RParen => open
            .len()
            .checked_sub(1)
            .filter(|&i| open[i] == Token::LParen),
        Token::RBracket => open
            .len()
            .checked_sub(1)
            .filter(|&i| open[i] == Token::LBracket),
        _ => None,
    };
    if let Some(i) = pair {
        open.truncate(i);
    }
}

#[cfg(test)]
mod tests {
    use crate::lexer::{Fill, Format};
    use std::thread;

    use super::*;
    use crate::lexer::tokenize;
    use BinaryOp::{Add, Div, Eq, Ge, Gt, Le, Lt, Mul, Ne, Rem, Sub};
    use LogicalOp::{And, Or};

    const NO_POS: Pos = Pos {
        file: 0,
        line: 0,
        col: 0,
    };

    // Requires exactly one error if parsing fails: the old error tests also
    // check that recovery does not report extra errors.
    fn parse_program(input: &str) -> Result<Program, ParseError> {
        let mut program = Parser::new(tokenize(input).unwrap())
            .parse()
            .map_err(|errors| match <[ParseError; 1]>::try_from(errors) {
                Ok([error]) => error,
                Err(errors) => panic!("{input}: expected one error, got {errors:?}"),
            })?;
        program.stmts.iter_mut().for_each(strip_stmt);
        program.expr.iter_mut().for_each(strip);
        program
            .type_names
            .iter_mut()
            .for_each(|(_, pos)| *pos = NO_POS);
        Ok(program)
    }

    fn parse_located(input: &str) -> Expr {
        let program = Parser::new(tokenize(input).unwrap()).parse().unwrap();
        program.expr.expect("program should end with an expression")
    }

    fn strip(expr: &mut Expr) {
        expr.pos = NO_POS;
        match &mut expr.kind {
            ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Char(_)
            | ExprKind::Float(_)
            | ExprKind::Var(_)
            | ExprKind::Return(None)
            | ExprKind::Break(None)
            | ExprKind::Continue => {}
            ExprKind::Call { callee, args } => {
                strip(callee);
                args.iter_mut().for_each(strip)
            }
            ExprKind::Array(args) | ExprKind::Tuple(args) | ExprKind::Interp(args) => {
                args.iter_mut().for_each(strip)
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    strip(key);
                    strip(value);
                }
            }
            ExprKind::Struct { fields, base, .. } => {
                for (_, pos, value) in fields {
                    *pos = NO_POS;
                    strip(value);
                }
                if let Some(base) = base {
                    strip(base);
                }
            }
            ExprKind::Access { target, path } => {
                strip(target);
                strip_path(path);
            }
            ExprKind::Binary { left, rest } => {
                strip(left);
                for (_, pos, right) in rest {
                    *pos = NO_POS;
                    strip(right);
                }
            }
            ExprKind::Logical { left, rest } => {
                strip(left);
                for (_, pos, right) in rest {
                    *pos = NO_POS;
                    strip(right);
                }
            }
            ExprKind::Range { start, end, .. } => {
                strip(start);
                strip(end);
            }
            ExprKind::Unary { operand, .. }
            | ExprKind::Formatted { value: operand, .. }
            | ExprKind::Ref {
                target: operand, ..
            }
            | ExprKind::Deref(operand)
            | ExprKind::Try(operand)
            | ExprKind::Return(Some(operand))
            | ExprKind::Break(Some(operand)) => strip(operand),
            ExprKind::Closure { params, body, .. } => {
                params.iter_mut().for_each(|p| p.pos = NO_POS);
                strip(body);
            }
            ExprKind::Block(block) => strip_block(block),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                strip(cond);
                strip_block(then_branch);
                else_branch.iter_mut().for_each(|e| strip(e));
            }
            ExprKind::IfLet {
                conditions,
                then_branch,
                else_branch,
            } => {
                conditions.iter_mut().for_each(strip_condition);
                strip_block(then_branch);
                else_branch.iter_mut().for_each(|e| strip(e));
            }
            ExprKind::Loop(body) => strip_block(body),
            ExprKind::While { cond, body } => {
                strip(cond);
                strip_block(body);
            }
            ExprKind::WhileLet { conditions, body } => {
                conditions.iter_mut().for_each(strip_condition);
                strip_block(body);
            }
            ExprKind::For {
                var_pos,
                iter,
                body,
                ..
            } => {
                *var_pos = NO_POS;
                strip(iter);
                strip_block(body);
            }
            ExprKind::Match { scrutinee, arms } => {
                strip(scrutinee);
                for arm in arms {
                    strip_pattern(&mut arm.pattern);
                    arm.guard.iter_mut().for_each(strip);
                    strip(&mut arm.body);
                }
            }
            ExprKind::Assign {
                path, op, value, ..
            } => {
                if let Some((_, pos)) = op {
                    *pos = NO_POS;
                }
                strip_path(path);
                strip(value);
            }
            ExprKind::AssignParts { target, value } => {
                strip_target(target);
                strip(value);
            }
            ExprKind::AssignThrough {
                call,
                path,
                op,
                value,
            } => {
                if let Some((_, pos)) = op {
                    *pos = NO_POS;
                }
                strip(call);
                strip_path(path);
                strip(value);
            }
        }
    }

    fn strip_target(target: &mut Target) {
        match target {
            Target::Skip => {}
            Target::Place(assignment) => strip(assignment),
            Target::Tuple(items) => items.iter_mut().for_each(strip_target),
        }
    }

    fn strip_condition(condition: &mut Condition) {
        match condition {
            Condition::Expr(value) => strip(value),
            Condition::Let(pattern, value) => {
                strip_pattern(pattern);
                strip(value);
            }
        }
    }

    fn strip_pattern(pattern: &mut Pattern) {
        pattern.pos = NO_POS;
        match &mut pattern.kind {
            PatternKind::Variant { fields, .. } | PatternKind::Tuple(fields) => {
                fields.iter_mut().for_each(strip_pattern)
            }
            PatternKind::Or(alternatives) => alternatives.iter_mut().for_each(strip_pattern),
            PatternKind::Struct { fields, .. } => {
                for (_, pos, field) in fields {
                    *pos = NO_POS;
                    strip_pattern(field);
                }
            }
            PatternKind::Bind {
                subpattern: Some(subpattern),
                ..
            } => strip_pattern(subpattern),
            PatternKind::Const(value) => strip(value),
            PatternKind::ConstRange { start, end, .. } => {
                start.iter_mut().chain(end).for_each(|end| strip(end));
            }
            _ => {}
        }
    }

    fn strip_path(path: &mut [(Pos, Access)]) {
        for (pos, step) in path {
            *pos = NO_POS;
            match step {
                Access::Index(index) => strip(index),
                Access::Slice { start, end } => start.iter_mut().chain(end).for_each(strip),
                Access::Field(_) => {}
                Access::Method { args, .. } => args.iter_mut().for_each(strip),
            }
        }
    }

    fn strip_block(block: &mut Block) {
        block.stmts.iter_mut().for_each(strip_stmt);
        block.expr.iter_mut().for_each(|e| strip(e));
    }

    fn strip_stmt(stmt: &mut Stmt) {
        match stmt {
            Stmt::Expr(value) => strip(value),
            Stmt::Let { value, pos, .. } => {
                *pos = NO_POS;
                strip(value);
            }
            Stmt::LetPattern {
                pattern,
                value,
                else_branch,
                ..
            } => {
                strip_pattern(pattern);
                strip(value);
                else_branch.iter_mut().for_each(strip);
            }
            Stmt::Const(decl) => {
                decl.pos = NO_POS;
                strip(&mut decl.value);
            }
            Stmt::Fn(decl) => strip_fn(decl),
            Stmt::Test(decl) => strip_fn(&mut decl.function),
            Stmt::Impl(decl) => {
                decl.pos = NO_POS;
                decl.methods.iter_mut().for_each(strip_fn);
            }
            Stmt::Trait(decl) => {
                decl.pos = NO_POS;
                for method in &mut decl.methods {
                    method.pos = NO_POS;
                    method.default.iter_mut().for_each(strip_fn);
                }
            }
            Stmt::Struct(decl) => {
                decl.pos = NO_POS;
                decl.fields.iter_mut().for_each(|f| f.pos = NO_POS);
            }
            Stmt::Enum(decl) => {
                decl.pos = NO_POS;
                for variant in &mut decl.variants {
                    variant.pos = NO_POS;
                    variant.names.iter_mut().for_each(|(_, pos)| *pos = NO_POS);
                }
            }
        }
    }

    fn strip_fn(decl: &mut FnDecl) {
        decl.pos = NO_POS;
        decl.params.iter_mut().for_each(|p| p.pos = NO_POS);
        strip_block(&mut decl.body);
    }

    fn errors(input: &str) -> Vec<String> {
        let errors = Parser::new(tokenize(input).unwrap()).parse().unwrap_err();
        errors.iter().map(ToString::to_string).collect()
    }

    fn parse(input: &str) -> Result<Expr, ParseError> {
        parse_program(input)
            .map(|program| program.expr.expect("program should end with an expression"))
    }

    fn expected(what: &'static str, found: Token) -> ParseErrorKind {
        ParseErrorKind::Expected { what, found }
    }

    fn at(kind: ParseErrorKind, line: usize, col: usize) -> ParseError {
        kind.at(Pos { file: 0, line, col })
    }

    fn int(n: i64) -> Expr {
        ExprKind::Int(n).at(NO_POS)
    }

    fn var(name: &str) -> Expr {
        ExprKind::Var(name.to_string()).at(NO_POS)
    }

    fn boolean(b: bool) -> Expr {
        ExprKind::Bool(b).at(NO_POS)
    }

    fn let_stmt(name: &str, value: Expr) -> Stmt {
        Stmt::Let {
            name: name.to_string(),
            mutable: false,
            ty: None,
            value,
            pos: NO_POS,
        }
    }

    fn call(name: &str, args: Vec<Expr>) -> Expr {
        apply(var(name), args)
    }

    fn apply(callee: Expr, args: Vec<Expr>) -> Expr {
        ExprKind::Call {
            callee: Box::new(callee),
            args,
        }
        .at(NO_POS)
    }

    fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
        bin_chain(left, vec![(op, right)])
    }

    fn bin_chain(left: Expr, rest: Vec<(BinaryOp, Expr)>) -> Expr {
        let rest = rest.into_iter().map(|(op, e)| (op, NO_POS, e)).collect();
        ExprKind::Binary {
            left: Box::new(left),
            rest,
        }
        .at(NO_POS)
    }

    fn array(items: Vec<Expr>) -> Expr {
        ExprKind::Array(items).at(NO_POS)
    }

    fn literal(name: &str, fields: Vec<(&str, Expr)>) -> Expr {
        let fields = fields
            .into_iter()
            .map(|(field, value)| (field.to_string(), NO_POS, value))
            .collect();
        ExprKind::Struct {
            name: name.to_string(),
            fields,
            base: None,
        }
        .at(NO_POS)
    }

    fn index(target: Expr, indexes: Vec<Expr>) -> Expr {
        accessed(target, indexes.into_iter().map(Access::Index).collect())
    }

    fn accessed(target: Expr, path: Vec<Access>) -> Expr {
        ExprKind::Access {
            target: Box::new(target),
            path: path.into_iter().map(|step| (NO_POS, step)).collect(),
        }
        .at(NO_POS)
    }

    fn slice(start: Option<Expr>, end: Option<Expr>) -> Access {
        Access::Slice { start, end }
    }

    fn field(name: &str) -> Access {
        Access::Field(name.to_string())
    }

    fn method(name: &str, args: Vec<Expr>) -> Access {
        Access::Method {
            name: name.to_string(),
            args,
        }
    }

    fn neg(operand: Expr) -> Expr {
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand: Box::new(operand),
        }
        .at(NO_POS)
    }

    fn not(operand: Expr) -> Expr {
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand: Box::new(operand),
        }
        .at(NO_POS)
    }

    fn logical(op: LogicalOp, left: Expr, right: Expr) -> Expr {
        logical_chain(left, vec![(op, right)])
    }

    fn logical_chain(left: Expr, rest: Vec<(LogicalOp, Expr)>) -> Expr {
        let rest = rest.into_iter().map(|(op, e)| (op, NO_POS, e)).collect();
        ExprKind::Logical {
            left: Box::new(left),
            rest,
        }
        .at(NO_POS)
    }

    fn block(stmts: Vec<Stmt>, expr: Option<Expr>) -> Expr {
        ExprKind::Block(Block {
            stmts,
            expr: expr.map(Box::new),
        })
        .at(NO_POS)
    }

    fn if_expr(cond: Expr, then_branch: Expr, else_branch: Option<Expr>) -> Expr {
        let ExprKind::Block(then_branch) = then_branch.kind else {
            panic!("then branch must be a block");
        };
        ExprKind::If {
            cond: Box::new(cond),
            then_branch,
            else_branch: else_branch.map(Box::new),
        }
        .at(NO_POS)
    }

    fn fn_decl(name: &str, params: &[(&str, Type)], ret: Type, body: Expr) -> Stmt {
        let ExprKind::Block(body) = body.kind else {
            panic!("function body must be a block");
        };
        Stmt::Fn(FnDecl {
            name: name.to_string(),
            pos: NO_POS,
            params: params
                .iter()
                .map(|(name, ty)| Param {
                    name: name.to_string(),
                    mutable: false,
                    ty: ty.clone(),
                    pos: NO_POS,
                })
                .collect(),
            ret,
            body,
        })
    }

    // A struct or an enum without type arguments.
    fn named(name: &str) -> Type {
        Type::Named(name.to_string(), Vec::new())
    }

    fn parse_type(input: &str) -> Result<Type, ParseError> {
        Parser::new(tokenize(input).unwrap()).ty()
    }

    fn while_expr(cond: Expr, body: Expr) -> Expr {
        let ExprKind::Block(body) = body.kind else {
            panic!("loop body must be a block");
        };
        ExprKind::While {
            cond: Box::new(cond),
            body,
        }
        .at(NO_POS)
    }

    fn range(start: Expr, end: Expr, inclusive: bool) -> Expr {
        ExprKind::Range {
            start: Box::new(start),
            end: Box::new(end),
            inclusive,
        }
        .at(NO_POS)
    }

    fn for_expr(var: &str, start: Expr, end: Expr, body: Expr) -> Expr {
        for_in(var, range(start, end, false), body)
    }

    fn for_in(var: &str, iter: Expr, body: Expr) -> Expr {
        let ExprKind::Block(body) = body.kind else {
            panic!("loop body must be a block");
        };
        ExprKind::For {
            var: var.to_string(),
            var_pos: NO_POS,
            iter: Box::new(iter),
            body,
        }
        .at(NO_POS)
    }

    fn ret(value: Option<Expr>) -> Expr {
        ExprKind::Return(value.map(Box::new)).at(NO_POS)
    }

    fn brk() -> Expr {
        ExprKind::Break(None).at(NO_POS)
    }

    fn cont() -> Expr {
        ExprKind::Continue.at(NO_POS)
    }

    fn pattern(kind: PatternKind) -> Pattern {
        Pattern { kind, pos: NO_POS }
    }

    fn match_expr(scrutinee: Expr, arms: Vec<(PatternKind, Expr)>) -> Expr {
        let arms = arms
            .into_iter()
            .map(|(kind, body)| Arm {
                pattern: pattern(kind),
                guard: None,
                body,
            })
            .collect();
        ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        }
        .at(NO_POS)
    }

    // Test threads have a 2 MB stack, too small for debug builds at the limit.
    fn on_big_stack(test: fn()) {
        thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(test)
            .unwrap()
            .join()
            .unwrap();
    }

    // Takes `n + 1` levels: the outer expression is one too.
    fn parens(n: usize) -> String {
        format!("{}1{}", "(".repeat(n), ")".repeat(n))
    }

    #[test]
    fn integer() {
        assert_eq!(parse("42"), Ok(int(42)));
    }

    #[test]
    fn parenthesized() {
        assert_eq!(parse("(42)"), Ok(int(42)));
    }

    #[test]
    fn nested_parens() {
        assert_eq!(parse("((42))"), Ok(int(42)));
    }

    #[test]
    fn multiplication_binds_tighter_than_addition() {
        assert_eq!(
            parse("1 + 2 * 3"),
            Ok(bin(Add, int(1), bin(Mul, int(2), int(3))))
        );
    }

    #[test]
    fn all_operators() {
        assert_eq!(
            parse("1 + 2 - 3 * 4 / 5"),
            Ok(bin_chain(
                int(1),
                vec![
                    (Add, int(2)),
                    (Sub, bin_chain(int(3), vec![(Mul, int(4)), (Div, int(5))]))
                ]
            ))
        );
    }

    #[test]
    fn subtraction_is_left_associative() {
        assert_eq!(
            parse("10 - 3 - 2"),
            Ok(bin_chain(int(10), vec![(Sub, int(3)), (Sub, int(2))]))
        );
    }

    #[test]
    fn division_is_left_associative() {
        assert_eq!(
            parse("8 / 4 / 2"),
            Ok(bin_chain(int(8), vec![(Div, int(4)), (Div, int(2))]))
        );
    }

    #[test]
    fn remainder_binds_like_multiplication() {
        assert_eq!(
            parse("1 + 7 % 3 * 2"),
            Ok(bin(
                Add,
                int(1),
                bin_chain(int(7), vec![(Rem, int(3)), (Mul, int(2))])
            ))
        );
    }

    #[test]
    fn parens_override_precedence() {
        assert_eq!(
            parse("(1 + 2) * 3"),
            Ok(bin(Mul, bin(Add, int(1), int(2)), int(3)))
        );
    }

    #[test]
    fn unary_minus() {
        assert_eq!(parse("-5"), Ok(neg(int(5))));
    }

    #[test]
    fn double_unary_minus() {
        assert_eq!(parse("--5"), Ok(neg(neg(int(5)))));
    }

    #[test]
    fn bitwise_operators() {
        for (code, grouped) in [
            ("a | b ^ c & d << e + f", "a | (b ^ (c & (d << (e + f))))"),
            ("a + b >> c & d ^ e | f", "((((a + b) >> c) & d) ^ e) | f"),
            ("a & b == c | d && e", "((a & b) == (c | d)) && e"),
            ("~a & -b", "(~a) & (-b)"),
            ("a & &b", "a & (&b)"),
            ("|x| x | 1", "|x| (x | 1)"),
            ("a << b > c >> d", "(a << b) > (c >> d)"),
            (
                "if c { a } else { b } & 1..5 | 2",
                "if c { a } else { b } & 1..5 | 2",
            ),
        ] {
            assert_eq!(
                parse(&format!("y = {code}")),
                parse(&format!("y = {grouped}")),
                "{code}"
            );
        }
        assert_ne!(parse("(a | b) & c"), parse("a | b & c"));
        // A block at the start of a statement ends it.
        for code in [
            "if c { } &a",
            "if c { } |x| x",
            "{ } &a",
            "match c { _ => 1 } |x| x",
        ] {
            let program = parse_program(code).unwrap();
            assert_eq!(
                (program.stmts.len(), program.expr.is_some()),
                (1, true),
                "{code}"
            );
        }
        assert_eq!(parse_program("if c { } *r <<= 1;").unwrap().stmts.len(), 2);
        for (code, error) in [
            ("a > > b;", "1:5: expected expression, found '>'"),
            ("5 &= 1;", "1:3: unexpected '&='"),
            ("(a, b) >>= c;", "1:8: unexpected '>>='"),
            ("a ^;", "1:4: expected expression, found ';'"),
        ] {
            assert_eq!(errors(code)[0], error, "{code}");
        }
        assert!(parse_program("let x: Option<Option<int>> = None;").is_ok());
    }

    #[test]
    fn unary_minus_binds_tighter_than_multiplication() {
        assert_eq!(parse("-2 * 3"), Ok(bin(Mul, neg(int(2)), int(3))));
    }

    #[test]
    fn unary_minus_after_binary_operator() {
        assert_eq!(parse("1 - -2"), Ok(bin(Sub, int(1), neg(int(2)))));
    }

    #[test]
    fn unary_minus_on_parenthesized_expr() {
        assert_eq!(parse("-(1 + 2)"), Ok(neg(bin(Add, int(1), int(2)))));
    }

    #[test]
    fn min_value_literal() {
        assert_eq!(parse("-9223372036854775808"), Ok(int(i64::MIN)));
    }

    #[test]
    fn bool_literals() {
        assert_eq!(parse("true"), Ok(boolean(true)));
        assert_eq!(parse("false"), Ok(boolean(false)));
    }

    #[test]
    fn string_literal() {
        assert_eq!(
            parse(r#"f("hi")"#),
            Ok(call("f", vec![ExprKind::Str("hi".to_string()).at(NO_POS)]))
        );
    }

    #[test]
    fn char_literal() {
        assert_eq!(
            parse("f('a')"),
            Ok(call("f", vec![ExprKind::Char('a').at(NO_POS)]))
        );
        assert_eq!(
            parse("match c { 'a' => 1, _ => 2 }"),
            Ok(match_expr(
                var("c"),
                vec![
                    (PatternKind::Char('a'), int(1)),
                    (PatternKind::Wildcard, int(2)),
                ]
            ))
        );
    }

    #[test]
    fn interpolation() {
        let text = |s: &str| ExprKind::Str(s.to_string()).at(NO_POS);
        assert_eq!(
            parse(r#""a{x + 1}{m["k"]}""#),
            Ok(ExprKind::Interp(vec![
                text("a"),
                bin(Add, var("x"), int(1)),
                index(var("m"), vec![text("k")]),
            ])
            .at(NO_POS))
        );
        let ExprKind::Interp(parts) = parse_located("\"a\n{ x }\"").kind else {
            panic!("expected an interpolated string");
        };
        assert_eq!(
            parts[1].pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
    }

    #[test]
    fn formats() {
        let formatted = |fill, width, decimals| {
            let base = None;
            let format = Format {
                base,
                fill,
                width,
                decimals,
                exponent: false,
            };
            let value = Box::new(bin(Add, var("a"), var("b")));
            Ok(ExprKind::Interp(vec![ExprKind::Formatted { value, format }.at(NO_POS)]).at(NO_POS))
        };
        for (format, tree) in [
            ("8", formatted(None, 8, None)),
            ("<8", formatted(Some(Fill::After), 8, None)),
            (">10.0", formatted(Some(Fill::Before), 10, Some(0))),
            ("05.10", formatted(Some(Fill::Zeros), 5, Some(10))),
            (".100", formatted(None, 0, Some(100))),
        ] {
            assert_eq!(parse(&format!("\"{{a + b:{format}}}\"")), tree, "{format}");
        }
        let not_a_format = "1:4: expected a format such as '8', '<8', '08', '.2' or 'x' after ':'";
        for format in [
            "", "abc", " 5", "5 ", ".2f", "0", "00", "<", "<08", "5.", ".", "0.2", "<.2", "5.1.2",
            ".2x", "0X", "<x", "d", "xx", "x8", "5 x", "E", "e.2", "ee", "xe", ".e", "e5",
        ] {
            let code = format!("\"{{x:{format}}}\"");
            assert_eq!(errors(&code), [not_a_format], "{format}");
        }
        // Not a format in braces of the expression.
        assert!(parse("\"{P { x:5}}\"").is_ok());
        assert!(parse("\"{|x: int| x}{[1:5]}\"").is_ok());
    }

    #[test]
    fn interpolation_errors() {
        assert_eq!(
            errors(r#"let a = "{}"; let b = "{1 2}"; let c = "{if}"; "{a}""#),
            [
                "1:11: expected expression, found '}'",
                "1:27: expected '}' after the expression in the string, found '2'",
                "1:44: expected expression, found '}'",
            ]
        );
    }

    #[test]
    fn array_literals() {
        assert_eq!(parse("[]"), Ok(array(vec![])));
        assert_eq!(
            parse("[1, x + 1, [2]]"),
            Ok(array(vec![
                int(1),
                bin(Add, var("x"), int(1)),
                array(vec![int(2)])
            ]))
        );
    }

    #[test]
    fn map_literals() {
        assert_eq!(parse("[:]"), Ok(ExprKind::Map(vec![]).at(NO_POS)));
        assert_eq!(
            parse("[1: x + 1, 2: [3],]"),
            Ok(ExprKind::Map(vec![
                (int(1), bin(Add, var("x"), int(1))),
                (int(2), array(vec![int(3)])),
            ])
            .at(NO_POS))
        );
        assert_eq!(
            parse("[1: 2, 3]"),
            Err(at(expected("':'", Token::RBracket), 1, 9))
        );
        assert_eq!(
            parse("[1, 2: 3]"),
            Err(at(expected("',' or ']'", Token::Colon), 1, 6))
        );
        assert_eq!(
            parse("[: 1]"),
            Err(at(expected("']'", Token::Int(1)), 1, 4))
        );
    }

    #[test]
    fn indexing() {
        assert_eq!(parse("a[0]"), Ok(index(var("a"), vec![int(0)])));
        assert_eq!(
            parse("a[i + 1][0]"),
            Ok(index(var("a"), vec![bin(Add, var("i"), int(1)), int(0)]))
        );
        assert_eq!(
            parse("[1, 2][0]"),
            Ok(index(array(vec![int(1), int(2)]), vec![int(0)]))
        );
    }

    #[test]
    fn slicing() {
        assert_eq!(
            parse("s[1..3]"),
            Ok(index(var("s"), vec![range(int(1), int(3), false)]))
        );
        assert_eq!(
            parse("s[i + 1..]"),
            Ok(accessed(
                var("s"),
                vec![slice(Some(bin(Add, var("i"), int(1))), None)]
            ))
        );
        assert_eq!(
            parse("s[..len(s)]"),
            Ok(accessed(
                var("s"),
                vec![slice(None, Some(call("len", vec![var("s")])))]
            ))
        );
        assert_eq!(
            parse("s[..]"),
            Ok(accessed(var("s"), vec![slice(None, None)]))
        );
        assert_eq!(
            parse("a[1..][0]"),
            Ok(accessed(
                var("a"),
                vec![slice(Some(int(1)), None), Access::Index(int(0))]
            ))
        );
    }

    #[test]
    fn slice_assignment() {
        assert_eq!(
            parse_program("s[1..] = t;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::Assign {
                        name: "s".to_string(),
                        deref: false,
                        path: vec![(NO_POS, slice(Some(int(1)), None))],
                        op: None,
                        value: Box::new(var("t"))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn block_like_expressions_are_not_indexed() {
        assert_eq!(
            parse_program("if x { }\n[1]"),
            Ok(Program {
                stmts: vec![Stmt::Expr(if_expr(var("x"), block(vec![], None), None))],
                expr: Some(array(vec![int(1)])),
                type_names: vec![],
                trait_names: vec![]
            })
        );
        assert_eq!(
            parse("(if x { [1] } else { [2] })[0]"),
            Ok(index(
                if_expr(
                    var("x"),
                    block(vec![], Some(array(vec![int(1)]))),
                    Some(block(vec![], Some(array(vec![int(2)]))))
                ),
                vec![int(0)]
            ))
        );
    }

    #[test]
    fn indexing_binds_tighter_than_unary_minus() {
        assert_eq!(parse("-a[0]"), Ok(neg(index(var("a"), vec![int(0)]))));
    }

    #[test]
    fn field_access() {
        assert_eq!(parse("p.x"), Ok(accessed(var("p"), vec![field("x")])));
        assert_eq!(
            parse("a[0].x[1..]"),
            Ok(accessed(
                var("a"),
                vec![Access::Index(int(0)), field("x"), slice(Some(int(1)), None)]
            ))
        );
        assert_eq!(
            parse("-f().x"),
            Ok(neg(accessed(call("f", vec![]), vec![field("x")])))
        );
        assert_eq!(
            parse("P {}.x"),
            Ok(accessed(literal("P", vec![]), vec![field("x")]))
        );
        assert_eq!(
            parse("s[p.x..p.y]"),
            Ok(index(
                var("s"),
                vec![range(
                    accessed(var("p"), vec![field("x")]),
                    accessed(var("p"), vec![field("y")]),
                    false
                )]
            ))
        );
    }

    #[test]
    fn method_call() {
        assert_eq!(
            parse("p.f()"),
            Ok(accessed(var("p"), vec![method("f", vec![])]))
        );
        assert_eq!(
            parse("a[0].f(1, x).g().y"),
            Ok(accessed(
                var("a"),
                vec![
                    Access::Index(int(0)),
                    method("f", vec![int(1), var("x")]),
                    method("g", vec![]),
                    field("y")
                ]
            ))
        );
        assert_eq!(
            parse("if p.eq(P {}) { 1 }"),
            Ok(if_expr(
                accessed(var("p"), vec![method("eq", vec![literal("P", vec![])])]),
                block(vec![], Some(int(1))),
                None
            ))
        );
    }

    #[test]
    fn comparison_binds_looser_than_arithmetic() {
        assert_eq!(
            parse("1 + 2 < 3 * 4"),
            Ok(bin(Lt, bin(Add, int(1), int(2)), bin(Mul, int(3), int(4))))
        );
    }

    #[test]
    fn all_comparison_operators() {
        assert_eq!(parse("1 == 2"), Ok(bin(Eq, int(1), int(2))));
        assert_eq!(parse("1 != 2"), Ok(bin(Ne, int(1), int(2))));
        assert_eq!(parse("1 < 2"), Ok(bin(Lt, int(1), int(2))));
        assert_eq!(parse("1 <= 2"), Ok(bin(Le, int(1), int(2))));
        assert_eq!(parse("1 > 2"), Ok(bin(Gt, int(1), int(2))));
        assert_eq!(parse("1 >= 2"), Ok(bin(Ge, int(1), int(2))));
    }

    #[test]
    fn parenthesized_comparison() {
        assert_eq!(
            parse("(1 < 2) == true"),
            Ok(bin(Eq, bin(Lt, int(1), int(2)), boolean(true)))
        );
    }

    #[test]
    fn logical_not() {
        assert_eq!(parse("!true"), Ok(not(boolean(true))));
        assert_eq!(parse("!!x"), Ok(not(not(var("x")))));
    }

    #[test]
    fn not_binds_tighter_than_comparison() {
        assert_eq!(parse("!a == b"), Ok(bin(Eq, not(var("a")), var("b"))));
    }

    #[test]
    fn and_binds_tighter_than_or() {
        assert_eq!(
            parse("a || b && c"),
            Ok(logical(Or, var("a"), logical(And, var("b"), var("c"))))
        );
        assert_eq!(
            parse("a && b || c"),
            Ok(logical(Or, logical(And, var("a"), var("b")), var("c")))
        );
    }

    #[test]
    fn logical_operators_are_left_associative() {
        assert_eq!(
            parse("a || b || c"),
            Ok(logical_chain(
                var("a"),
                vec![(Or, var("b")), (Or, var("c"))]
            ))
        );
    }

    #[test]
    fn comparison_binds_tighter_than_and() {
        assert_eq!(
            parse("1 < x && x < 3"),
            Ok(logical(
                And,
                bin(Lt, int(1), var("x")),
                bin(Lt, var("x"), int(3))
            ))
        );
    }

    #[test]
    fn variable() {
        assert_eq!(parse("x"), Ok(var("x")));
    }

    #[test]
    fn variable_in_expression() {
        assert_eq!(
            parse("x * (y + 1)"),
            Ok(bin(Mul, var("x"), bin(Add, var("y"), int(1))))
        );
    }

    #[test]
    fn call_without_arguments() {
        assert_eq!(parse("f()"), Ok(call("f", vec![])));
    }

    #[test]
    fn call_with_arguments() {
        assert_eq!(
            parse("f(1, x + 2)"),
            Ok(call("f", vec![int(1), bin(Add, var("x"), int(2))]))
        );
    }

    #[test]
    fn call_in_expression() {
        assert_eq!(
            parse("1 + f(g(2)) * 3"),
            Ok(bin(
                Add,
                int(1),
                bin(Mul, call("f", vec![call("g", vec![int(2)])]), int(3))
            ))
        );
    }

    #[test]
    fn call_of_any_expression() {
        assert_eq!(
            parse("fs[0](1)"),
            Ok(apply(index(var("fs"), vec![int(0)]), vec![int(1)]))
        );
        assert_eq!(
            parse("f(1)(2)"),
            Ok(apply(call("f", vec![int(1)]), vec![int(2)]))
        );
        assert_eq!(
            parse("(p.f)(1).x"),
            Ok(accessed(
                apply(accessed(var("p"), vec![field("f")]), vec![int(1)]),
                vec![field("x")]
            ))
        );
        assert_eq!(
            parse("p.m()(1)"),
            Ok(apply(
                accessed(var("p"), vec![method("m", vec![])]),
                vec![int(1)]
            ))
        );
        // A call is located at the name of the function, or else at `(`.
        assert_eq!(
            parse_located("f(1)(2)").pos,
            Pos {
                file: 0,
                line: 1,
                col: 5
            }
        );
    }

    #[test]
    fn closures() {
        let param = |name: &str, mutable, ty| Param {
            name: name.to_string(),
            mutable,
            ty,
            pos: NO_POS,
        };
        let closure = |params, ret, body| {
            ExprKind::Closure {
                params,
                ret,
                body: Box::new(body),
            }
            .at(NO_POS)
        };
        // The body takes in as much as it can.
        assert_eq!(
            parse("|x: int, mut y: str,| x + 1"),
            Ok(closure(
                vec![param("x", false, Type::Int), param("y", true, Type::Str)],
                None,
                bin(Add, var("x"), int(1))
            ))
        );
        // A parameter without its type has `Type::Never` until the checker
        // finds it.
        assert_eq!(
            parse("|a, b: int| a"),
            Ok(closure(
                vec![param("a", false, Type::Never), param("b", false, Type::Int)],
                None,
                var("a")
            ))
        );
        assert_eq!(
            parse("f(|x: int| x, || -> int { 1 })"),
            Ok(call(
                "f",
                vec![
                    closure(vec![param("x", false, Type::Int)], None, var("x")),
                    closure(vec![], Some(Type::Int), block(vec![], Some(int(1))))
                ]
            ))
        );
        assert_eq!(
            parse("while c { || { return; }; }"),
            Ok(while_expr(
                var("c"),
                block(
                    vec![Stmt::Expr(closure(
                        vec![],
                        None,
                        block(vec![Stmt::Expr(ret(None))], None)
                    ))],
                    None
                )
            ))
        );
    }

    #[test]
    fn block_expression() {
        assert_eq!(
            parse("{ let x = 1; x + 1 }"),
            Ok(block(
                vec![let_stmt("x", int(1))],
                Some(bin(Add, var("x"), int(1)))
            ))
        );
    }

    #[test]
    fn empty_block() {
        assert_eq!(parse("{}"), Ok(block(vec![], None)));
    }

    #[test]
    fn block_in_expression() {
        assert_eq!(
            parse("1 + { 2 }"),
            Ok(bin(Add, int(1), block(vec![], Some(int(2)))))
        );
    }

    #[test]
    fn nested_blocks() {
        assert_eq!(
            parse("{ { 1 } }"),
            Ok(block(vec![], Some(block(vec![], Some(int(1))))))
        );
    }

    #[test]
    fn block_statement_without_semicolon() {
        assert_eq!(
            parse_program("{ print(1); } 2"),
            Ok(Program {
                stmts: vec![Stmt::Expr(block(
                    vec![Stmt::Expr(call("print", vec![int(1)]))],
                    None
                ))],
                expr: Some(int(2)),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn if_without_else() {
        assert_eq!(
            parse("if x { 1 }"),
            Ok(if_expr(var("x"), block(vec![], Some(int(1))), None))
        );
    }

    #[test]
    fn if_else() {
        assert_eq!(
            parse("if a < b { a } else { b }"),
            Ok(if_expr(
                bin(Lt, var("a"), var("b")),
                block(vec![], Some(var("a"))),
                Some(block(vec![], Some(var("b"))))
            ))
        );
    }

    #[test]
    fn else_if_chain() {
        assert_eq!(
            parse("if a { 1 } else if b { 2 } else { 3 }"),
            Ok(if_expr(
                var("a"),
                block(vec![], Some(int(1))),
                Some(if_expr(
                    var("b"),
                    block(vec![], Some(int(2))),
                    Some(block(vec![], Some(int(3))))
                ))
            ))
        );
    }

    #[test]
    fn if_let() {
        let circle = PatternKind::Variant {
            name: "S::C".to_string(),
            fields: vec![pattern(PatternKind::Bind {
                name: "r".to_string(),
                mutable: false,
                subpattern: None,
            })],
        };
        let ExprKind::Block(then_branch) = block(vec![], Some(var("r"))).kind else {
            unreachable!();
        };
        let if_let = |else_branch| ExprKind::IfLet {
            conditions: vec![Condition::Let(pattern(circle.clone()), var("s"))],
            then_branch: then_branch.clone(),
            else_branch,
        };
        assert_eq!(
            parse("if let S::C(r) = s { r }"),
            Ok(if_let(None).at(NO_POS))
        );
        assert_eq!(
            parse("if a { 1 } else if let S::C(r) = s { r } else { 0 }"),
            Ok(if_expr(
                var("a"),
                block(vec![], Some(int(1))),
                Some(if_let(Some(Box::new(block(vec![], Some(int(0)))))).at(NO_POS))
            ))
        );
        assert_eq!(parse("if let S::C(r) = s { r } 1"), Ok(int(1)));
    }

    #[test]
    fn while_let() {
        assert_eq!(parse("while let 0 | 1 = n { break; } 1"), Ok(int(1)));
        let ExprKind::Block(body) = block(vec![Stmt::Expr(brk())], None).kind else {
            unreachable!();
        };
        let or = PatternKind::Or(vec![
            pattern(PatternKind::Int(0)),
            pattern(PatternKind::Int(1)),
        ]);
        assert_eq!(
            parse("while let 0 | 1 = n { break; }"),
            Ok(ExprKind::WhileLet {
                conditions: vec![Condition::Let(pattern(or), var("n"))],
                body,
            }
            .at(NO_POS))
        );
    }

    #[test]
    fn conditions_with_let() {
        let bind = |name: &str| pattern(binding_kind(name.to_string()));
        let some = |code: &str| match parse(code).unwrap().kind {
            ExprKind::IfLet { conditions, .. } | ExprKind::WhileLet { conditions, .. } => {
                conditions
            }
            other => panic!("{code}: {other:?}"),
        };
        let expected = [
            Condition::Expr(logical(LogicalOp::And, var("a"), var("b"))),
            Condition::Let(bind("n"), var("x")),
            Condition::Expr(bin(Gt, var("n"), int(3))),
            Condition::Let(bind("m"), var("n")),
        ];
        for word in ["if", "while"] {
            let code = format!("{word} a && b && let n = x && n > 3 && let m = n {{}}");
            assert_eq!(some(&code), expected, "{code}");
        }
        // In parentheses `||` and `&&` are parts of a value.
        assert_eq!(some("if (a || b) && let n = (a && b) {}").len(), 2);
        // Without `let` it is still one expression.
        assert!(matches!(
            parse("if a && b || c {}").unwrap().kind,
            ExprKind::If { .. }
        ));
        for (code, column) in [
            ("if let n = x || a {}", 14),
            ("if let n = x && a || b {}", 19),
            ("if a || let n = x {}", 6),
            ("if a || b && let n = x {}", 6),
            ("while a || b || c && let n = x {}", 14),
        ] {
            let error = format!("1:{column}: '||' next to 'let' needs parentheses");
            assert_eq!(errors(code), [error], "{code}");
        }
        for (code, column) in [
            ("if (let n = x) {}", 5),
            ("if (a && let n = x) {}", 10),
            ("if f(a && let n = x) {}", 11),
            ("let b = a && let n = x;", 14),
            ("match x { n if a && let m = n => 1 }", 21),
        ] {
            let error = format!("1:{column}: expected expression, found 'let'");
            assert_eq!(errors(code)[0], error, "{code}");
        }
    }

    #[test]
    fn assignments_of_parts() {
        let place = |place: &str| {
            let assignment = parse(&format!("{place} = 0")).unwrap();
            let mut assignment = Box::new(assignment);
            *assigned(&mut assignment) = var(PART);
            Target::Place(assignment)
        };
        let target = Target::Tuple(vec![
            place("a"),
            Target::Tuple(vec![place("b[i].x"), Target::Skip]),
            place("*r"),
        ]);
        let value = Box::new(call("f", vec![]));
        assert_eq!(
            parse("(a, (b[i].x, _), *r) = f()"),
            Ok(ExprKind::AssignParts { target, value }.at(NO_POS))
        );
        // `(a)` is only `a`.
        assert_eq!(parse("(a) = 1"), parse("a = 1"));
        for (code, error) in [
            ("(a, 5) = (1, 2);", "1:8: unexpected '='"),
            ("(a, (b, f())) = c;", "1:15: unexpected '='"),
            ("(a, b.len()) = c;", "1:14: unexpected '='"),
            ("(a, b) += c;", "1:8: unexpected '+='"),
        ] {
            assert_eq!(errors(code)[0], error, "{code}");
        }
    }

    #[test]
    fn if_in_expression() {
        assert_eq!(
            parse("1 + if c { 2 } else { 3 }"),
            Ok(bin(
                Add,
                int(1),
                if_expr(
                    var("c"),
                    block(vec![], Some(int(2))),
                    Some(block(vec![], Some(int(3))))
                )
            ))
        );
    }

    #[test]
    fn if_statement_without_semicolon() {
        assert_eq!(
            parse_program("if c { print(1); } 2"),
            Ok(Program {
                stmts: vec![Stmt::Expr(if_expr(
                    var("c"),
                    block(vec![Stmt::Expr(call("print", vec![int(1)]))], None),
                    None
                ))],
                expr: Some(int(2)),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn assignment() {
        assert_eq!(
            parse_program("x = x + 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::Assign {
                        name: "x".to_string(),
                        deref: false,
                        path: vec![],
                        op: None,
                        value: Box::new(bin(Add, var("x"), int(1)))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    // `*` before a call writes through the reference it returns, and so do
    // fields and indexes after it. `*` before them derefs the place instead.
    #[test]
    fn assignment_through_a_call() {
        assert_eq!(
            parse_program("*f(a) += 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::AssignThrough {
                        call: Box::new(call("f", vec![var("a")])),
                        path: vec![],
                        op: Some((Add, NO_POS)),
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        assert!(parse_program("*p.x() = 1;").is_ok());
        assert_eq!(
            parse_program("f(a).x[0] = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::AssignThrough {
                        call: Box::new(call("f", vec![var("a")])),
                        path: vec![
                            (NO_POS, Access::Field("x".to_string())),
                            (NO_POS, Access::Index(int(0)))
                        ],
                        op: None,
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        // The call ends at the last method, which the receiver comes before.
        assert_eq!(
            parse_program("p.q().r().x = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::AssignThrough {
                        call: Box::new(accessed(
                            var("p"),
                            vec![method("q", vec![]), method("r", vec![])]
                        )),
                        path: vec![(NO_POS, Access::Field("x".to_string()))],
                        op: None,
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        // `*` writes through what `f().r` gives, so the call takes the field
        // along. The checker tells whether it holds a reference.
        assert_eq!(
            parse_program("*f().r = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::AssignThrough {
                        call: Box::new(accessed(
                            call("f", vec![]),
                            vec![Access::Field("r".to_string())]
                        )),
                        path: vec![],
                        op: None,
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        // The checker tells whether `p.x` holds a reference.
        assert_eq!(
            parse_program("*p.x = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::Assign {
                        name: "p".to_string(),
                        deref: true,
                        path: vec![(NO_POS, Access::Field("x".to_string()))],
                        op: None,
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn index_assignment() {
        assert_eq!(
            parse_program("a[0][i] = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::Assign {
                        name: "a".to_string(),
                        deref: false,
                        path: vec![
                            (NO_POS, Access::Index(int(0))),
                            (NO_POS, Access::Index(var("i")))
                        ],
                        op: None,
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn compound_assignment() {
        assert_eq!(
            parse_program("x -= 1; a[i] %= y + 2;"),
            Ok(Program {
                stmts: vec![
                    Stmt::Expr(Expr {
                        kind: ExprKind::Assign {
                            name: "x".to_string(),
                            deref: false,
                            path: vec![],
                            op: Some((Sub, NO_POS)),
                            value: Box::new(int(1))
                        },
                        pos: NO_POS
                    }),
                    Stmt::Expr(Expr {
                        kind: ExprKind::Assign {
                            name: "a".to_string(),
                            deref: false,
                            path: vec![(NO_POS, Access::Index(var("i")))],
                            op: Some((Rem, NO_POS)),
                            value: Box::new(bin(Add, var("y"), int(2)))
                        },
                        pos: NO_POS
                    })
                ],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        for (input, op) in [("x += 1;", Add), ("x *= 1;", Mul), ("x /= 1;", Div)] {
            let Ok(Program { stmts, .. }) = parse_program(input) else {
                panic!("{input}: expected a program");
            };
            let [
                Stmt::Expr(Expr {
                    kind: ExprKind::Assign { op: found, .. },
                    ..
                }),
            ] = &stmts[..]
            else {
                panic!("{input}: expected one assignment");
            };
            assert_eq!(*found, Some((op, NO_POS)), "{input}");
        }
    }

    #[test]
    fn field_assignment() {
        assert_eq!(
            parse_program("p.x = 1; a[0].x += 2;"),
            Ok(Program {
                stmts: vec![
                    Stmt::Expr(Expr {
                        kind: ExprKind::Assign {
                            name: "p".to_string(),
                            deref: false,
                            path: vec![(NO_POS, field("x"))],
                            op: None,
                            value: Box::new(int(1))
                        },
                        pos: NO_POS
                    }),
                    Stmt::Expr(Expr {
                        kind: ExprKind::Assign {
                            name: "a".to_string(),
                            deref: false,
                            path: vec![(NO_POS, Access::Index(int(0))), (NO_POS, field("x"))],
                            op: Some((Add, NO_POS)),
                            value: Box::new(int(2))
                        },
                        pos: NO_POS
                    })
                ],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn assignment_is_an_expression() {
        let assign = |name: &str, op: Option<BinaryOp>, value| Expr {
            kind: ExprKind::Assign {
                name: name.to_string(),
                deref: false,
                path: vec![],
                op: op.map(|op| (op, NO_POS)),
                value: Box::new(value),
            },
            pos: NO_POS,
        };
        assert_eq!(parse("x = 1"), Ok(assign("x", None, int(1))));
        assert_eq!(
            parse("a = b += 1"),
            Ok(assign("a", None, assign("b", Some(Add), int(1))))
        );
        assert_eq!(
            parse("f(x = 1)"),
            Ok(call("f", vec![assign("x", None, int(1))]))
        );
        assert_eq!(
            parse("match 1 { _ => n += 1 }"),
            Ok(match_expr(
                int(1),
                vec![(PatternKind::Wildcard, assign("n", Some(Add), int(1)))]
            ))
        );
    }

    #[test]
    fn tuples() {
        let tuple = |items| ExprKind::Tuple(items).at(NO_POS);
        let bind = |name: &str| PatternKind::Bind {
            name: name.to_string(),
            mutable: false,
            subpattern: None,
        };
        let tuple_pattern =
            |items: Vec<PatternKind>| PatternKind::Tuple(items.into_iter().map(pattern).collect());
        assert_eq!(
            parse("(1, (2, 3))"),
            Ok(tuple(vec![int(1), tuple(vec![int(2), int(3)])]))
        );
        assert_eq!(parse("((1))"), Ok(int(1)));
        assert_eq!(
            parse("t.0.1"),
            Ok(accessed(var("t"), vec![field("0"), field("1")]))
        );
        assert_eq!(
            parse_type("((int, [str]), bool)"),
            Ok(Type::Tuple(vec![
                Type::Tuple(vec![Type::Int, Type::Array(Box::new(Type::Str))]),
                Type::Bool
            ]))
        );
        assert_eq!(parse_type("(int)"), Ok(Type::Int));
        assert_eq!(parse("((1,),)"), Ok(tuple(vec![tuple(vec![int(1)])])));
        assert_eq!(parse_type("(int,)"), Ok(Type::Tuple(vec![Type::Int])));
        assert_eq!(
            parse("match t { (x,) => x }"),
            Ok(match_expr(
                var("t"),
                vec![(tuple_pattern(vec![bind("x")]), var("x"))]
            ))
        );
        assert_eq!(
            parse("match t { (0, _) => 1, x => 2 }"),
            Ok(match_expr(
                var("t"),
                vec![
                    (
                        tuple_pattern(vec![PatternKind::Int(0), PatternKind::Wildcard]),
                        int(1)
                    ),
                    (bind("x"), int(2))
                ]
            ))
        );
        let a_b = tuple_pattern(vec![
            bind("a"),
            tuple_pattern(vec![bind("b"), PatternKind::Wildcard]),
        ]);
        assert_eq!(
            parse_program("let (a, (b, _)): (int, (int, int)) = t;"),
            Ok(Program {
                stmts: vec![Stmt::LetPattern {
                    pattern: pattern(a_b.clone()),
                    ty: Some(Type::Tuple(vec![
                        Type::Int,
                        Type::Tuple(vec![Type::Int, Type::Int])
                    ])),
                    value: var("t"),
                    else_branch: None,
                }],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        let item = Stmt::LetPattern {
            pattern: pattern(a_b),
            ty: None,
            value: var(FOR_ITEM),
            else_branch: None,
        };
        assert_eq!(
            parse("for (a, (b, _)) in x { a; }"),
            Ok(for_in(
                FOR_ITEM,
                var("x"),
                block(vec![item, Stmt::Expr(var("a"))], None)
            ))
        );
    }

    #[test]
    fn mut_patterns() {
        let bind = |name: &str, mutable| PatternKind::Bind {
            name: name.to_string(),
            mutable,
            subpattern: None,
        };
        assert_eq!(
            parse("match x { E::A(mut n) | E::B(n) => n }"),
            Ok(match_expr(
                var("x"),
                vec![(
                    PatternKind::Or(vec![
                        pattern(PatternKind::Variant {
                            name: "E::A".to_string(),
                            fields: vec![pattern(bind("n", true))],
                        }),
                        pattern(PatternKind::Variant {
                            name: "E::B".to_string(),
                            fields: vec![pattern(bind("n", false))],
                        }),
                    ]),
                    var("n")
                )]
            ))
        );
        let item = Stmt::LetPattern {
            pattern: pattern(PatternKind::Tuple(vec![
                pattern(bind("a", true)),
                pattern(PatternKind::Wildcard),
            ])),
            ty: None,
            value: var(FOR_ITEM),
            else_branch: None,
        };
        assert_eq!(
            parse("for (mut a, _) in x {}"),
            Ok(for_in(FOR_ITEM, var("x"), block(vec![item], None)))
        );
    }

    #[test]
    fn at_patterns() {
        let at = |name: &str, mutable, subpattern| PatternKind::Bind {
            name: name.to_string(),
            mutable,
            subpattern: Some(Box::new(pattern(subpattern))),
        };
        // `|` takes in less than `@` does.
        assert_eq!(
            parse("match x { n @ 1 | n @ 2..=3 => n }"),
            Ok(match_expr(
                var("x"),
                vec![(
                    PatternKind::Or(vec![
                        pattern(at("n", false, PatternKind::Int(1))),
                        pattern(at("n", false, PatternKind::Range(2, 3))),
                    ]),
                    var("n")
                )]
            ))
        );
        assert_eq!(
            parse("match x { mut n @ (1 | 2) => n }"),
            Ok(match_expr(
                var("x"),
                vec![(
                    at(
                        "n",
                        true,
                        PatternKind::Or(vec![
                            pattern(PatternKind::Int(1)),
                            pattern(PatternKind::Int(2))
                        ])
                    ),
                    var("n")
                )]
            ))
        );
        let pair = PatternKind::Tuple(vec![
            pattern(PatternKind::Wildcard),
            pattern(PatternKind::Wildcard),
        ]);
        assert_eq!(
            parse_program("let (t @ (_, _),) = x;").map(|p| p.stmts),
            Ok(vec![Stmt::LetPattern {
                pattern: pattern(PatternKind::Tuple(vec![pattern(at("t", false, pair))])),
                ty: None,
                value: var("x"),
                else_branch: None,
            }])
        );
    }

    #[test]
    fn equality_is_not_assignment() {
        assert_eq!(parse("x == 1"), Ok(bin(Eq, var("x"), int(1))));
    }

    #[test]
    fn while_loop() {
        assert_eq!(
            parse("while i < 3 { i }"),
            Ok(while_expr(
                bin(Lt, var("i"), int(3)),
                block(vec![], Some(var("i")))
            ))
        );
    }

    #[test]
    fn while_statement_without_semicolon() {
        assert_eq!(
            parse_program("while c {} 1"),
            Ok(Program {
                stmts: vec![Stmt::Expr(while_expr(var("c"), block(vec![], None)))],
                expr: Some(int(1)),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn for_loop() {
        assert_eq!(
            parse("for i in 0..n { i }"),
            Ok(for_expr(
                "i",
                int(0),
                var("n"),
                block(vec![], Some(var("i")))
            ))
        );
    }

    #[test]
    fn inclusive_for_loop() {
        let iter = range(int(0), var("n"), true);
        assert_eq!(
            parse("for i in 0..=n {}"),
            Ok(for_in("i", iter, block(vec![], None)))
        );
    }

    #[test]
    fn ranges() {
        assert_eq!(parse("0..n"), Ok(range(int(0), var("n"), false)));
        // `..` binds looser than arithmetic and comparison.
        assert_eq!(
            parse("a + 1..=b * 2"),
            Ok(range(
                bin(Add, var("a"), int(1)),
                bin(Mul, var("b"), int(2)),
                true
            ))
        );
        assert_eq!(
            parse("[0..1, 2..3]"),
            Ok(array(vec![
                range(int(0), int(1), false),
                range(int(2), int(3), false)
            ]))
        );
        assert!(parse_program("let r: Range = 0..n;").is_ok());
    }

    #[test]
    fn for_bounds_are_expressions() {
        assert_eq!(
            parse("for i in a + 1..len(s) { continue; }"),
            Ok(for_expr(
                "i",
                bin(Add, var("a"), int(1)),
                call("len", vec![var("s")]),
                block(vec![Stmt::Expr(cont())], None)
            ))
        );
    }

    #[test]
    fn for_over_array() {
        assert_eq!(
            parse("for x in a { x }"),
            Ok(for_in("x", var("a"), block(vec![], Some(var("x")))))
        );
        assert_eq!(
            parse("for x in f(a)[1..] {}"),
            Ok(for_in(
                "x",
                accessed(call("f", vec![var("a")]), vec![slice(Some(int(1)), None)]),
                block(vec![], None)
            ))
        );
        assert_eq!(
            parse("for x in 0 {}"),
            Ok(for_in("x", int(0), block(vec![], None)))
        );
    }

    #[test]
    fn for_statement_without_semicolon() {
        assert_eq!(
            parse_program("for _ in 0..3 {} 1"),
            Ok(Program {
                stmts: vec![Stmt::Expr(for_expr(
                    "_",
                    int(0),
                    int(3),
                    block(vec![], None)
                ))],
                expr: Some(int(1)),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn function_declaration() {
        assert_eq!(
            parse_program("fn add(a: int, b: int) -> int { a + b } add(1, 2)"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "add",
                    &[("a", Type::Int), ("b", Type::Int)],
                    Type::Int,
                    block(vec![], Some(bin(Add, var("a"), var("b"))))
                )],
                expr: Some(call("add", vec![int(1), int(2)])),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn function_without_parameters() {
        assert_eq!(
            parse_program("fn zero() -> int { 0 }"),
            Ok(Program {
                stmts: vec![fn_decl("zero", &[], Type::Int, block(vec![], Some(int(0))))],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn return_statement() {
        assert_eq!(
            parse_program("fn f() -> int { return 1; }"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "f",
                    &[],
                    Type::Int,
                    block(vec![Stmt::Expr(ret(Some(int(1))))], None)
                )],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn return_without_value() {
        assert_eq!(
            parse_program("fn f() { return }"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "f",
                    &[],
                    Type::Unit,
                    block(vec![], Some(ret(None)))
                )],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn return_takes_whole_expression() {
        assert_eq!(
            parse_program("fn f() -> int { return 1 + 2; }"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "f",
                    &[],
                    Type::Int,
                    block(vec![Stmt::Expr(ret(Some(bin(Add, int(1), int(2)))))], None)
                )],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn types() {
        assert_eq!(parse_type("int"), Ok(Type::Int));
        assert_eq!(parse_type("bool"), Ok(Type::Bool));
        assert_eq!(parse_type("str"), Ok(Type::Str));
        assert_eq!(parse_type("char"), Ok(Type::Char));
        assert_eq!(parse_type("()"), Ok(Type::Unit));
        assert_eq!(
            parse_type("[[int]]"),
            Ok(Type::Array(Box::new(Type::Array(Box::new(Type::Int)))))
        );
        assert_eq!(
            parse_type("Map<str, [int]>"),
            Ok(Type::Map(
                Box::new(Type::Str),
                Box::new(Type::Array(Box::new(Type::Int)))
            ))
        );
        assert_eq!(
            parse_type("fn(int, bool) -> int"),
            Ok(Type::Fn {
                params: vec![Type::Int, Type::Bool],
                ret: Box::new(Type::Int),
                mutable: false
            })
        );
        assert_eq!(
            parse_type("fn()"),
            Ok(Type::Fn {
                params: vec![],
                ret: Box::new(Type::Unit),
                mutable: false,
            })
        );
        assert_eq!(
            parse_type("fn mut(int)"),
            Ok(Type::Fn {
                params: vec![Type::Int],
                ret: Box::new(Type::Unit),
                mutable: true,
            })
        );
    }

    #[test]
    fn type_display() {
        for source in [
            "int",
            "bool",
            "str",
            "()",
            "fn()",
            "fn(int, fn(int) -> bool) -> fn() -> int",
            "[[str]]",
            "fn([int]) -> [bool]",
            "Pair<int, [Option<str>]>",
            "Option<Option<int>>",
        ] {
            assert_eq!(parse_type(source).unwrap().to_string(), source);
        }
        assert_eq!(Type::Never.to_string(), "_");
    }

    #[test]
    fn function_with_types() {
        assert_eq!(
            parse_program("fn apply(f: fn(int) -> int, x: int) -> int { f(x) }"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "apply",
                    &[
                        (
                            "f",
                            Type::Fn {
                                params: vec![Type::Int],
                                ret: Box::new(Type::Int),
                                mutable: false,
                            }
                        ),
                        ("x", Type::Int)
                    ],
                    Type::Int,
                    block(vec![], Some(call("f", vec![var("x")])))
                )],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn mut_parameter() {
        let Stmt::Fn(mut expected) = fn_decl(
            "f",
            &[("n", Type::Int), ("m", Type::Int)],
            Type::Unit,
            block(vec![], None),
        ) else {
            unreachable!()
        };
        expected.params[0].mutable = true;
        assert_eq!(
            parse_program("fn f(mut n: int, m: int) {}"),
            Ok(Program {
                stmts: vec![Stmt::Fn(expected)],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn struct_declaration() {
        let field = |name: &str, ty| Field {
            is_pub: false,
            name: name.to_string(),
            ty,
            pos: NO_POS,
        };
        assert_eq!(
            parse_program("struct P { x: int, kids: [P] } struct E {}"),
            Ok(Program {
                stmts: vec![
                    Stmt::Struct(StructDecl {
                        name: "P".to_string(),
                        pos: NO_POS,
                        type_params: vec![],
                        fields: vec![
                            field("x", Type::Int),
                            field("kids", Type::Array(Box::new(named("P")))),
                        ],
                    }),
                    Stmt::Struct(StructDecl {
                        name: "E".to_string(),
                        pos: NO_POS,
                        type_params: vec![],
                        fields: vec![],
                    }),
                ],
                expr: None,
                type_names: vec![(named("P"), NO_POS)],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn struct_with_references() {
        let field = |name: &str, mutable| Field {
            is_pub: false,
            name: name.to_string(),
            ty: Type::Ref {
                target: Box::new(Type::Int),
                mutable,
            },
            pos: NO_POS,
        };
        assert_eq!(
            parse_program("struct W { r: &int, m: &mut int }"),
            Ok(Program {
                stmts: vec![Stmt::Struct(StructDecl {
                    name: "W".to_string(),
                    pos: NO_POS,
                    type_params: vec![],
                    fields: vec![field("r", false), field("m", true)],
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        let misplaced = "a reference can only be the type of a parameter, a variable, a struct field or what a function returns";
        assert_eq!(
            errors("struct W { r: [&int] }")[0],
            format!("1:16: {misplaced}")
        );
        assert_eq!(
            errors("enum E { A(&int) }")[0],
            format!("1:12: {misplaced}")
        );
    }

    #[test]
    fn enum_declaration() {
        let variant = |name: &str, fields| Variant {
            name: name.to_string(),
            pos: NO_POS,
            fields,
            names: Vec::new(),
        };
        let shape = named("Shape");
        assert_eq!(
            parse_program("enum Shape { Circle(int), Pair(Shape, [Shape]), Empty }"),
            Ok(Program {
                stmts: vec![Stmt::Enum(EnumDecl {
                    name: "Shape".to_string(),
                    pos: NO_POS,
                    type_params: vec![],
                    variants: vec![
                        variant("Circle", vec![Type::Int]),
                        variant("Pair", vec![shape.clone(), Type::Array(Box::new(shape))]),
                        variant("Empty", vec![]),
                    ],
                })],
                expr: None,
                type_names: vec![(named("Shape"), NO_POS), (named("Shape"), NO_POS)],
                trait_names: vec![]
            })
        );
        assert_eq!(
            parse("Shape::Circle(1) == Shape::Empty"),
            Ok(bin(
                Eq,
                call("Shape::Circle", vec![int(1)]),
                var("Shape::Empty")
            ))
        );
    }

    #[test]
    fn named_variant_fields() {
        let Stmt::Enum(decl) = &parse_program("enum E { A { x: int, y: str } }")
            .unwrap()
            .stmts[0]
        else {
            panic!("expected an enum");
        };
        let a = &decl.variants[0];
        assert_eq!(a.fields, [Type::Int, Type::Str]);
        assert_eq!(
            a.names,
            [("x".to_string(), NO_POS), ("y".to_string(), NO_POS)]
        );
        assert_eq!(
            parse("E::A { x: 1, y }"),
            Ok(literal("E::A", vec![("x", int(1)), ("y", var("y"))]))
        );
        let kind = PatternKind::Struct {
            name: "E::A".to_string(),
            fields: vec![("x".to_string(), NO_POS, pattern(PatternKind::Int(0)))],
            rest: true,
        };
        assert_eq!(
            parse("match e { E::A { x: 0, .. } => 1 }"),
            Ok(match_expr(var("e"), vec![(kind, int(1))]))
        );
    }

    #[test]
    fn match_expression() {
        let bind = |name: &str| PatternKind::Bind {
            name: name.to_string(),
            mutable: false,
            subpattern: None,
        };
        let rect = PatternKind::Variant {
            name: "Shape::Rect".to_string(),
            fields: vec![pattern(bind("w")), pattern(PatternKind::Wildcard)],
        };
        let empty = PatternKind::Variant {
            name: "Shape::Empty".to_string(),
            fields: vec![],
        };
        assert_eq!(
            parse("match s { Shape::Rect(w, _) => w, Shape::Empty => { 0 } x => 1 }"),
            Ok(match_expr(
                var("s"),
                vec![
                    (rect, var("w")),
                    (empty, block(vec![], Some(int(0)))),
                    (bind("x"), int(1)),
                ]
            ))
        );
        assert_eq!(
            parse(r#"match n { -1 => "a", true => "b", "c" => P {}, _ => "d", }"#),
            Ok(match_expr(
                var("n"),
                vec![
                    (
                        PatternKind::Int(-1),
                        ExprKind::Str("a".to_string()).at(NO_POS)
                    ),
                    (
                        PatternKind::Bool(true),
                        ExprKind::Str("b".to_string()).at(NO_POS)
                    ),
                    (PatternKind::Str("c".to_string()), literal("P", vec![])),
                    (
                        PatternKind::Wildcard,
                        ExprKind::Str("d".to_string()).at(NO_POS)
                    ),
                ]
            ))
        );
        // Like `if`, `match` at the start of a statement needs no `;` after it.
        assert_eq!(parse("match x { _ => {} } 1"), Ok(int(1)));
    }

    #[test]
    fn nested_patterns_and_guards() {
        let variant = |name: &str, fields: Vec<PatternKind>| PatternKind::Variant {
            name: name.to_string(),
            fields: fields.into_iter().map(pattern).collect(),
        };
        let or = |alternatives: Vec<PatternKind>| {
            PatternKind::Or(alternatives.into_iter().map(pattern).collect())
        };
        let some_circle = variant("O::S", vec![variant("S::C", vec![PatternKind::Int(0)])]);
        let rect = variant(
            "S::R",
            vec![
                or(vec![PatternKind::Int(1), PatternKind::Int(2)]),
                PatternKind::Bind {
                    name: "h".to_string(),
                    mutable: false,
                    subpattern: None,
                },
            ],
        );
        let mut expected = match_expr(
            var("o"),
            vec![
                (or(vec![some_circle, variant("O::N", vec![])]), int(0)),
                (rect, int(1)),
                (
                    PatternKind::Bind {
                        name: "m".to_string(),
                        mutable: false,
                        subpattern: None,
                    },
                    int(2),
                ),
            ],
        );
        if let ExprKind::Match { arms, .. } = &mut expected.kind {
            arms[2].guard = Some(bin(Gt, var("m"), int(0)));
        }
        assert_eq!(
            parse("match o { O::S(S::C(0)) | O::N => 0, S::R(1 | 2, h) => 1, m if m > 0 => 2 }"),
            Ok(expected)
        );
    }

    #[test]
    fn range_patterns() {
        let arms = [
            ("1..=5", PatternKind::Range(1, 5)),
            ("1..5", PatternKind::Range(1, 4)),
            ("-3..", PatternKind::Range(-3, i64::MAX)),
            ("..=-1", PatternKind::Range(i64::MIN, -1)),
            ("..0", PatternKind::Range(i64::MIN, -1)),
            ("5..=5", PatternKind::Range(5, 5)),
        ];
        for (source, kind) in arms {
            assert_eq!(
                parse(&format!("match x {{ {source} => 1 }}")),
                Ok(match_expr(var("x"), vec![(kind, int(1))])),
                "{source}"
            );
        }
        let or = PatternKind::Or(vec![
            pattern(PatternKind::Range(0, 9)),
            pattern(PatternKind::Range(100, i64::MAX)),
        ]);
        assert_eq!(
            parse("match x { 0..10 | 100.. => 1 }"),
            Ok(match_expr(var("x"), vec![(or, int(1))]))
        );
    }

    #[test]
    fn char_range_patterns() {
        for (source, first, last) in [
            ("'a'..='z'", 'a', 'z'),
            ("'a'..'z'", 'a', 'y'),
            ("'a'..", 'a', char::MAX),
            ("..='z'", '\0', 'z'),
            ("..'z'", '\0', 'y'),
            (r"..'\u{e000}'", '\0', '\u{d7ff}'),
        ] {
            let kind = PatternKind::CharRange(first, last);
            assert_eq!(
                parse(&format!("match x {{ {source} => 1 }}")),
                Ok(match_expr(var("x"), vec![(kind, int(1))])),
                "{source}"
            );
        }
        for source in ["'z'..='a'", "'a'..'a'", r"..'\0'"] {
            assert_eq!(
                errors(&format!("match x {{ {source} => 1 }}"))[0],
                "1:11: range pattern matches no value",
                "{source}"
            );
        }
    }

    #[test]
    fn constants_in_patterns() {
        let end = |end: Expr| Some(Box::new(end));
        let range = |start, end, inclusive| PatternKind::ConstRange {
            start,
            end,
            inclusive,
        };
        for (source, kind) in [
            ("A", PatternKind::Const(Box::new(var("A")))),
            ("A..", range(end(var("A")), None, false)),
            ("..A", range(None, end(var("A")), false)),
            ("-1..A", range(end(int(-1)), end(var("A")), false)),
            ("A..=5", range(end(var("A")), end(int(5)), true)),
            ("A..=A", range(end(var("A")), end(var("A")), true)),
        ] {
            let code = format!("match 1 {{ {source} => 1 }} const A: int = 1;");
            let program = parse_program(&code).unwrap();
            let expected = Stmt::Expr(match_expr(int(1), vec![(kind, int(1))]));
            assert_eq!(program.stmts[0], expected, "{source}");
        }
        for (pattern, error) in [
            ("A @ 1", "1:29: A is a constant"),
            ("mut A", "1:33: A is a constant"),
            ("-A", "1:30: expected integer after '-', found 'A'"),
            ("A..=", "1:34: expected end of range, found '=>'"),
            ("0..x", "1:32: expected '=>', found 'x'"),
        ] {
            let code = format!("const A: int = 1; match 1 {{ {pattern} => 1 }}");
            assert_eq!(errors(&code)[0], error, "{pattern}");
        }
        // A type can have the name of a constant.
        let code = "const A: int = 1; enum A { B } match A::B { A::B => 1 }";
        assert!(parse_program(code).is_ok());
    }

    #[test]
    fn struct_patterns() {
        let field = |name: &str, kind| (name.to_string(), NO_POS, pattern(kind));
        let bind = |name: &str, mutable| PatternKind::Bind {
            name: name.to_string(),
            mutable,
            subpattern: None,
        };
        let kind = PatternKind::Struct {
            name: "P".to_string(),
            fields: vec![
                field("x", bind("x", false)),
                field("y", PatternKind::Int(0)),
                field("z", bind("z", true)),
            ],
            rest: true,
        };
        assert_eq!(
            parse("match p { P { x, y: 0, mut z, .. } => 1 }"),
            Ok(match_expr(var("p"), vec![(kind, int(1))]))
        );
        // `let` and `for` take struct patterns that match any value.
        let tuple = PatternKind::Tuple(vec![
            pattern(bind("a", false)),
            pattern(PatternKind::Wildcard),
        ]);
        let kind = PatternKind::Struct {
            name: "P".to_string(),
            fields: vec![field("x", bind("x", false)), field("y", tuple)],
            rest: false,
        };
        let program = parse_program("let P { x, y: (a, _) } = p;").unwrap();
        assert!(
            matches!(&program.stmts[..], [Stmt::LetPattern { pattern, .. }] if pattern.kind == kind)
        );
        assert!(parse("for P { x, .. } in ps { x; }").is_ok());
    }

    #[test]
    fn let_patterns() {
        let kinds = |input: &str| {
            let program = parse_program(input).unwrap();
            let kinds: Vec<PatternKind> = (program.stmts.into_iter())
                .map(|stmt| match stmt {
                    Stmt::LetPattern { mut pattern, .. } => {
                        strip_pattern(&mut pattern);
                        pattern.kind
                    }
                    stmt => panic!("not a let pattern: {stmt:?}"),
                })
                .collect();
            kinds
        };
        let variant = PatternKind::Variant {
            name: "W::A".to_string(),
            fields: vec![pattern(PatternKind::Wildcard)],
        };
        let either = PatternKind::Or(vec![
            pattern(PatternKind::Bool(true)),
            pattern(PatternKind::Bool(false)),
        ]);
        assert_eq!(
            kinds("let W::A(_) = w; let true | false = b;"),
            [variant, either]
        );
        // A name alone, with `mut` or not, is still a plain `let`.
        assert!(matches!(
            &parse_program("let mut x: int = 1;").unwrap().stmts[..],
            [Stmt::Let { .. }]
        ));
        assert!(parse("for W::A(x) in ws { x; }").is_ok());
        assert!(parse("for mut x in a { x; }").is_ok());
    }

    #[test]
    fn qualified_names() {
        assert_eq!(parse("P::new(1)"), Ok(call("P::new", vec![int(1)])));
        assert_eq!(parse("P::new"), Ok(var("P::new")));
        assert_eq!(
            parse("P::new().x"),
            Ok(accessed(call("P::new", vec![]), vec![field("x")]))
        );
    }

    #[test]
    fn references() {
        let borrow = |target: Expr, mutable| {
            ExprKind::Ref {
                target: Box::new(target),
                mutable,
            }
            .at(NO_POS)
        };
        let deref = ExprKind::Deref(Box::new(var("r"))).at(NO_POS);
        assert_eq!(
            parse("f(&mut a[0], &b, *r)"),
            Ok(call(
                "f",
                vec![
                    borrow(index(var("a"), vec![int(0)]), true),
                    borrow(var("b"), false),
                    deref.clone()
                ]
            ))
        );
        assert_eq!(parse("*r * 2"), Ok(bin(Mul, deref, int(2))));
        assert_eq!(
            parse_program("*r += 1;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(Expr {
                    kind: ExprKind::Assign {
                        name: "r".to_string(),
                        deref: true,
                        path: vec![],
                        op: Some((Add, NO_POS)),
                        value: Box::new(int(1))
                    },
                    pos: NO_POS
                })],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        let ref_int = |mutable| Type::Ref {
            target: Box::new(Type::Int),
            mutable,
        };
        let callback = Type::Fn {
            params: vec![ref_int(true), ref_int(false)],
            ret: Box::new(Type::Unit),
            mutable: false,
        };
        assert_eq!(
            parse_program("fn f(x: &mut int, y: &int, g: fn(&mut int, &int)) {}"),
            Ok(Program {
                stmts: vec![fn_decl(
                    "f",
                    &[("x", ref_int(true)), ("y", ref_int(false)), ("g", callback)],
                    Type::Unit,
                    block(vec![], None)
                )],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
        assert_eq!(
            parse_program("let r: &int = &a;"),
            Ok(Program {
                stmts: vec![Stmt::Let {
                    name: "r".to_string(),
                    mutable: false,
                    ty: Some(ref_int(false)),
                    value: borrow(var("a"), false),
                    pos: NO_POS
                }],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn break_and_return_with_values() {
        let program = parse_program("loop { break 1 + 2; }").unwrap();
        let sum = parse("1 + 2").unwrap();
        let brk = ExprKind::Break(Some(Box::new(sum))).at(NO_POS);
        let ExprKind::Block(body) = block(vec![Stmt::Expr(brk)], None).kind else {
            unreachable!();
        };
        let expr = program.expr.expect("the loop is the value");
        assert_eq!(expr, ExprKind::Loop(body).at(NO_POS));
        // Neither takes what stands after it for its value.
        for code in [
            "loop { match 1 { 1 => break, _ => continue, } }",
            "fn f() { match 1 { 1 => return, _ => {} } }",
            "fn f() { g(return); [return]; }",
            "loop { for _ in 0..break {} }",
            "loop { if break {} }",
        ] {
            assert!(parse_program(code).is_ok(), "{code}");
        }
        for (code, error) in [
            ("loop 5", "1:6: expected '{', found '5'"),
            ("let loop = 1;", "1:5: expected pattern, found 'loop'"),
            ("break 5;", "1:1: 'break' outside of a loop"),
            ("loop { || break 1; }", "1:11: 'break' outside of a loop"),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
    }

    #[test]
    fn constants() {
        let program = parse_program("const A: int = 1 + 2;").unwrap();
        let decl = ConstDecl {
            name: "A".to_string(),
            pos: NO_POS,
            ty: Type::Int,
            value: bin(Add, int(1), int(2)),
        };
        assert_eq!(program.stmts, [Stmt::Const(decl)]);
        for (code, error) in [
            ("const A = 1;", "1:9: expected ':', found '='"),
            (
                "const _: int = 1;",
                "1:7: expected constant name after 'const', found '_'",
            ),
            ("const None: int = 1;", "1:7: None is already declared"),
            (
                "fn f() { const A: int = 1; }",
                "1:10: 'const' cannot be used in a block",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        // Recovery stops before a constant.
        assert_eq!(
            errors("let a = ; const = 1; let b = (1 const A: int = ;"),
            [
                "1:9: expected expression, found ';'",
                "1:17: expected constant name after 'const', found '='",
                "1:33: expected ',' or ')', found 'const'",
                "1:48: expected expression, found ';'",
            ]
        );
    }

    #[test]
    fn let_else_syntax() {
        let program = parse_program("let Some(n) = x else { 1; };").unwrap();
        let Stmt::LetPattern { else_branch, .. } = &program.stmts[0] else {
            panic!("not a let pattern: {program:?}");
        };
        let one = Stmt::Expr(ExprKind::Int(1).at(NO_POS));
        assert_eq!(else_branch, &Some(block(vec![one], None)));
        for (code, error) in [
            ("let n = 5 else { 1; };", "1:11: expected ';', found 'else'"),
            (
                "let Some(n) = x else 1;",
                "1:22: expected '{' after 'else', found '1'",
            ),
            (
                "let Some(n) = x else { 1; } n;",
                "1:29: expected ';', found 'n'",
            ),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
    }

    #[test]
    fn names_of_built_in_variants_are_taken() {
        for (code, error) in [
            ("fn Some(x: int) {}", "1:4: Some is already declared"),
            ("{ fn None() {} }", "1:6: None is already declared"),
            ("fn f(Err: int) {}", "1:6: Err is already declared"),
            ("let f = |Ok: int| 1;", "1:10: Ok is already declared"),
            ("let mut None = 5;", "1:9: None is already declared"),
            ("let S { None } = s;", "1:9: None is already declared"),
            ("let (a, mut Ok) = s;", "1:13: Ok is already declared"),
        ] {
            assert_eq!(errors(code), [error], "{code}");
        }
        assert_eq!(parse("None"), parse("Option::None"));
        assert_eq!(parse("Err(1)"), parse("Result::Err(1)"));
        assert_eq!(
            parse_program("match x { Some(_) | None => 1 }"),
            parse_program("match x { Option::Some(_) | Option::None => 1 }")
        );
    }

    #[test]
    fn impl_declaration() {
        let Stmt::Fn(len) = fn_decl(
            "len",
            &[("self", named("P"))],
            Type::Int,
            block(vec![], Some(accessed(var("self"), vec![field("x")]))),
        ) else {
            panic!("fn_decl makes a function");
        };
        let Stmt::Fn(mut add) = fn_decl(
            "add",
            &[("self", named("P")), ("n", Type::Int)],
            Type::Unit,
            block(vec![], None),
        ) else {
            panic!("fn_decl makes a function");
        };
        add.params[0].mutable = true;
        let Stmt::Fn(new) = fn_decl(
            "new",
            &[("x", Type::Int)],
            named("P"),
            block(vec![], Some(literal("P", vec![("x", var("x"))]))),
        ) else {
            panic!("fn_decl makes a function");
        };
        let ref_self = |mutable| Type::Ref {
            target: Box::new(named("P")),
            mutable,
        };
        let Stmt::Fn(inc) = fn_decl(
            "inc",
            &[("self", ref_self(true))],
            Type::Unit,
            block(vec![], None),
        ) else {
            panic!("fn_decl makes a function");
        };
        let Stmt::Fn(get) = fn_decl(
            "get",
            &[("self", ref_self(false))],
            Type::Unit,
            block(vec![], None),
        ) else {
            panic!("fn_decl makes a function");
        };
        assert_eq!(
            parse_program(
                "impl P { pub fn len(self) -> int { self.x } fn add(mut self, n: int) {}
                 pub fn new(x: int) -> P { P { x: x } } fn inc(&mut self) {} fn get(&self) {} }"
            ),
            Ok(Program {
                stmts: vec![Stmt::Impl(ImplDecl {
                    of: None,
                    name: "P".to_string(),
                    pos: NO_POS,
                    ty: named("P"),
                    methods: vec![len, add, new, inc, get],
                    private: ["add", "inc", "get"].map(str::to_string).to_vec(),
                })],
                expr: None,
                type_names: vec![(named("P"), NO_POS), (named("P"), NO_POS)],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn generic_declarations() {
        let program = parse_program(
            "enum O<T> { S(T), N } struct P<A, B> { a: A, b: O<B> }
             fn f<T>(x: T) -> [T] { [] } impl<T> P<T, int> { fn get(self) -> T { self.a } }
             let t: T = 1;",
        )
        .unwrap();
        let param = |name: &str| Type::Param {
            name: name.to_string(),
            bounds: Vec::new(),
        };
        let [
            Stmt::Enum(o),
            Stmt::Struct(p),
            Stmt::Fn(f),
            Stmt::Impl(methods),
            Stmt::Let { ty, .. },
        ] = &program.stmts[..]
        else {
            panic!("expected four declarations and a let");
        };
        assert_eq!(o.type_params, [("T".to_string(), vec![])]);
        assert_eq!(o.variants[0].fields, [param("T")]);
        assert_eq!(
            p.type_params,
            [("A".to_string(), vec![]), ("B".to_string(), vec![])]
        );
        assert_eq!(
            p.fields[1].ty,
            Type::Named("O".to_string(), vec![param("B")])
        );
        assert_eq!(
            f.ty(),
            Type::Fn {
                params: vec![param("T")],
                ret: Box::new(Type::Array(Box::new(param("T")))),
                mutable: false,
            }
        );
        let self_ty = Type::Named("P".to_string(), vec![param("T"), Type::Int]);
        assert_eq!(
            methods.methods[0].ty(),
            Type::Fn {
                params: vec![self_ty.clone()],
                ret: Box::new(param("T")),
                mutable: false,
            }
        );
        // A type parameter is a type only inside its declaration.
        assert_eq!(ty, &Some(named("T")));
        assert_eq!(
            program.type_names,
            [
                (Type::Named("O".to_string(), vec![param("B")]), NO_POS),
                (self_ty, NO_POS),
                (named("T"), NO_POS)
            ]
        );
    }

    #[test]
    fn type_param_bounds() {
        let program = parse_program(
            "impl<T: Eq> P<T> { fn f<U>(self, u: U) {} } fn g<A: Ord, B>(a: A, b: B) {}",
        )
        .unwrap();
        let param = |name: &str, bound: Option<Bound>| Type::Param {
            name: name.to_string(),
            bounds: bound.into_iter().collect(),
        };
        let [Stmt::Impl(methods), Stmt::Fn(g)] = &program.stmts[..] else {
            panic!("expected an impl and a function");
        };
        let self_ty = Type::Named("P".to_string(), vec![param("T", Some(Bound::Eq))]);
        assert_eq!(
            methods.methods[0].ty(),
            Type::Fn {
                params: vec![self_ty, param("U", None)],
                ret: Box::new(Type::Unit),
                mutable: false,
            }
        );
        assert_eq!(
            g.ty(),
            Type::Fn {
                params: vec![param("A", Some(Bound::Ord)), param("B", None)],
                ret: Box::new(Type::Unit),
                mutable: false,
            }
        );
        let program = parse_program("struct S<K: Ord, V> { m: Map<K, V> } enum E<T: Eq> { A(T) }");
        let [Stmt::Struct(s), Stmt::Enum(e)] = &program.unwrap().stmts[..] else {
            panic!("expected a struct and an enum");
        };
        let key = Box::new(param("K", Some(Bound::Ord)));
        assert_eq!(
            s.type_params,
            [
                ("K".to_string(), vec![Bound::Ord]),
                ("V".to_string(), vec![])
            ]
        );
        assert_eq!(s.fields[0].ty, Type::Map(key, Box::new(param("V", None))));
        assert_eq!(e.type_params, [("T".to_string(), vec![Bound::Eq])]);
        assert_eq!(e.variants[0].fields, [param("T", Some(Bound::Eq))]);
    }

    #[test]
    fn self_type() {
        let with = parse_program(
            "impl<T> P<T, int> {
                 fn new(a: T) -> Self { Self { a: a, b: Self::zero() } }
                 fn all(self) -> [Self] { match self.e { Self::E(x) => [self], _ => [] } }
             }",
        );
        let without = parse_program(
            "impl<T> P<T, int> {
                 fn new(a: T) -> P<T, int> { P { a: a, b: P::zero() } }
                 fn all(self) -> [P<T, int>] { match self.e { P::E(x) => [self], _ => [] } }
             }",
        );
        assert_eq!(with.map(|p| p.stmts), without.map(|p| p.stmts));
    }

    #[test]
    fn struct_literal() {
        assert_eq!(
            parse("P { y: a + 1, x: [Q {}] }"),
            Ok(literal(
                "P",
                vec![
                    ("y", bin(Add, var("a"), int(1))),
                    ("x", array(vec![literal("Q", vec![])]))
                ]
            ))
        );
        // `x` alone is `x: x`, and `..p` gives the fields left out.
        let mut update = literal("P", vec![("x", var("x")), ("y", int(1))]);
        if let ExprKind::Struct { base, .. } = &mut update.kind {
            *base = Some(Box::new(call("f", vec![])));
        }
        assert_eq!(parse("P { x, y: 1, ..f() }"), Ok(update));
        let ExprKind::Struct { base, .. } = parse("P { ..p }").unwrap().kind else {
            panic!("expected a struct literal");
        };
        assert_eq!(base, Some(Box::new(var("p"))));
    }

    #[test]
    fn struct_literal_in_condition_needs_parentheses() {
        assert_eq!(
            parse("if x == (P {}) { P {} }"),
            Ok(if_expr(
                bin(Eq, var("x"), literal("P", vec![])),
                block(vec![], Some(literal("P", vec![]))),
                None
            ))
        );
        assert_eq!(
            parse("while f(P {}) {}"),
            Ok(while_expr(
                call("f", vec![literal("P", vec![])]),
                block(vec![], None)
            ))
        );
        assert_eq!(
            parse("if x {}"),
            Ok(if_expr(var("x"), block(vec![], None), None))
        );
    }

    #[test]
    fn break_and_continue() {
        assert_eq!(
            parse("while x { if y { break; } continue }"),
            Ok(while_expr(
                var("x"),
                block(
                    vec![Stmt::Expr(if_expr(
                        var("y"),
                        block(vec![Stmt::Expr(brk())], None),
                        None
                    ))],
                    Some(cont())
                )
            ))
        );
    }

    #[test]
    fn break_in_nested_loop() {
        assert_eq!(
            parse("while x { while y { break; } break; }"),
            Ok(while_expr(
                var("x"),
                block(
                    vec![
                        Stmt::Expr(while_expr(var("y"), block(vec![Stmt::Expr(brk())], None))),
                        Stmt::Expr(brk())
                    ],
                    None
                )
            ))
        );
    }

    #[test]
    fn infix_expressions_are_located_at_their_operator() {
        let expr = parse_located("a * (b +\n  c)");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 1,
                col: 3
            }
        );
        let ExprKind::Binary { left, rest } = expr.kind else {
            panic!("expected a binary expression");
        };
        assert_eq!(
            left.pos,
            Pos {
                file: 0,
                line: 1,
                col: 1
            }
        );
        let [(_, _, right)] = &rest[..] else {
            panic!("expected one operator");
        };
        assert_eq!(
            right.pos,
            Pos {
                file: 0,
                line: 1,
                col: 8
            }
        );
        let ExprKind::Binary { rest, .. } = &right.kind else {
            panic!("expected a binary expression");
        };
        assert_eq!(
            rest[0].2.pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
    }

    #[test]
    fn index_is_located_at_its_bracket() {
        let expr = parse_located("a[0]\n  [1]");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
        let ExprKind::Access { path, .. } = expr.kind else {
            panic!("expected an index expression");
        };
        let positions: Vec<Pos> = path.iter().map(|(pos, _)| *pos).collect();
        assert_eq!(
            positions,
            [
                Pos {
                    file: 0,
                    line: 1,
                    col: 2
                },
                Pos {
                    file: 0,
                    line: 2,
                    col: 3
                }
            ]
        );
    }

    #[test]
    fn field_is_located_at_its_name() {
        let expr = parse_located("a[0].\n  x");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
        let ExprKind::Access { path, .. } = expr.kind else {
            panic!("expected an access expression");
        };
        let positions: Vec<Pos> = path.iter().map(|(pos, _)| *pos).collect();
        assert_eq!(
            positions,
            [
                Pos {
                    file: 0,
                    line: 1,
                    col: 2
                },
                Pos {
                    file: 0,
                    line: 2,
                    col: 3
                }
            ]
        );
    }

    #[test]
    fn chain_is_located_at_its_last_operator() {
        let expr = parse_located("a - b\n  + c");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
        let ExprKind::Binary { rest, .. } = expr.kind else {
            panic!("expected a binary expression");
        };
        let positions: Vec<Pos> = rest.iter().map(|(_, pos, _)| *pos).collect();
        assert_eq!(
            positions,
            [
                Pos {
                    file: 0,
                    line: 1,
                    col: 3
                },
                Pos {
                    file: 0,
                    line: 2,
                    col: 3
                }
            ]
        );
    }

    #[test]
    fn other_expressions_are_located_at_their_first_token() {
        let expr = parse_located("if x {\n  -f(y)\n} else {}");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 1,
                col: 1
            }
        );
        let ExprKind::If {
            cond,
            then_branch,
            else_branch: Some(else_branch),
        } = expr.kind
        else {
            panic!("expected an if expression with else");
        };
        assert_eq!(
            cond.pos,
            Pos {
                file: 0,
                line: 1,
                col: 4
            }
        );
        assert_eq!(
            else_branch.pos,
            Pos {
                file: 0,
                line: 3,
                col: 8
            }
        );
        let neg = then_branch
            .expr
            .expect("then branch should end with an expression");
        assert_eq!(
            neg.pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
        let ExprKind::Unary { operand: call, .. } = neg.kind else {
            panic!("expected a unary expression");
        };
        assert_eq!(
            call.pos,
            Pos {
                file: 0,
                line: 2,
                col: 4
            }
        );
    }

    #[test]
    fn for_is_located_at_its_keyword() {
        let expr = parse_located("for\n  i in 0..3 {}");
        assert_eq!(
            expr.pos,
            Pos {
                file: 0,
                line: 1,
                col: 1
            }
        );
        let ExprKind::For { var_pos, .. } = expr.kind else {
            panic!("expected a for loop");
        };
        assert_eq!(
            var_pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
    }

    #[test]
    fn compound_assignment_is_located_at_its_operator() {
        let program = Parser::new(tokenize("a[0]\n  *= 2;").unwrap())
            .parse()
            .unwrap();
        let [
            Stmt::Expr(Expr {
                kind: ExprKind::Assign { op, .. },
                pos,
            }),
        ] = &program.stmts[..]
        else {
            panic!("expected one assignment");
        };
        assert_eq!(
            *pos,
            Pos {
                file: 0,
                line: 1,
                col: 1
            }
        );
        assert_eq!(
            *op,
            Some((
                Mul,
                Pos {
                    file: 0,
                    line: 2,
                    col: 3
                }
            ))
        );
    }

    #[test]
    fn struct_parts_are_located() {
        let source = "struct P {\n  x: [Q] }\nlet p: fn(R) = P {\n  x: [] };";
        let program = Parser::new(tokenize(source).unwrap()).parse().unwrap();
        assert_eq!(
            program.type_names,
            [
                (
                    named("Q"),
                    Pos {
                        file: 0,
                        line: 2,
                        col: 7
                    }
                ),
                (
                    named("R"),
                    Pos {
                        file: 0,
                        line: 3,
                        col: 11
                    }
                )
            ]
        );
        let [Stmt::Struct(decl), Stmt::Let { value, .. }] = &program.stmts[..] else {
            panic!("expected a struct and a let");
        };
        assert_eq!(
            decl.pos,
            Pos {
                file: 0,
                line: 1,
                col: 8
            }
        );
        assert_eq!(
            decl.fields[0].pos,
            Pos {
                file: 0,
                line: 2,
                col: 3
            }
        );
        assert_eq!(
            value.pos,
            Pos {
                file: 0,
                line: 3,
                col: 16
            }
        );
        let ExprKind::Struct { fields, .. } = &value.kind else {
            panic!("expected a struct literal");
        };
        assert_eq!(
            fields[0].1,
            Pos {
                file: 0,
                line: 4,
                col: 3
            }
        );
    }

    #[test]
    fn empty_program() {
        assert_eq!(
            parse_program(""),
            Ok(Program {
                stmts: vec![],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn let_statement() {
        assert_eq!(
            parse_program("let x = 1 + 2;"),
            Ok(Program {
                stmts: vec![let_stmt("x", bin(Add, int(1), int(2)))],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn let_mut_statement() {
        assert_eq!(
            parse_program("let mut x = 1;"),
            Ok(Program {
                stmts: vec![Stmt::Let {
                    name: "x".to_string(),
                    mutable: true,
                    ty: None,
                    value: int(1),
                    pos: NO_POS
                }],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn let_with_type() {
        assert_eq!(
            parse_program("let a: [int] = [];"),
            Ok(Program {
                stmts: vec![Stmt::Let {
                    name: "a".to_string(),
                    mutable: false,
                    ty: Some(Type::Array(Box::new(Type::Int))),
                    value: array(vec![]),
                    pos: NO_POS
                }],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn statements_then_expression() {
        assert_eq!(
            parse_program("let x = 1; let y = x; y"),
            Ok(Program {
                stmts: vec![let_stmt("x", int(1)), let_stmt("y", var("x"))],
                expr: Some(var("y")),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn expression_statement() {
        assert_eq!(
            parse_program("1 + 2;"),
            Ok(Program {
                stmts: vec![Stmt::Expr(bin(Add, int(1), int(2)))],
                expr: None,
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn mixed_statements() {
        assert_eq!(
            parse_program("1; let x = 2; x; x + 1"),
            Ok(Program {
                stmts: vec![
                    Stmt::Expr(int(1)),
                    let_stmt("x", int(2)),
                    Stmt::Expr(var("x")),
                ],
                expr: Some(bin(Add, var("x"), int(1))),
                type_names: vec![],
                trait_names: vec![]
            })
        );
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            expected("')'", Token::Int(42)).to_string(),
            "expected ')', found '42'"
        );
        assert_eq!(
            expected("expression", Token::Eof).to_string(),
            "expected expression, found end of input"
        );
        assert_eq!(
            ParseErrorKind::Unexpected(Token::Let).to_string(),
            "unexpected 'let'"
        );
        assert_eq!(
            ParseErrorKind::IntegerTooLarge.to_string(),
            "integer literal is too large"
        );
        assert_eq!(
            ParseErrorKind::ReturnOutsideFn.to_string(),
            "'return' outside of a function"
        );
        assert_eq!(
            ParseErrorKind::BreakOutsideLoop.to_string(),
            "'break' outside of a loop"
        );
        assert_eq!(
            ParseErrorKind::ContinueOutsideLoop.to_string(),
            "'continue' outside of a loop"
        );
        assert_eq!(
            ParseErrorKind::TooDeep.to_string(),
            "nesting is too deep, the limit is 256"
        );
        assert_eq!(
            at(expected("expression", Token::Eof), 1, 4).to_string(),
            "1:4: expected expression, found end of input"
        );
    }

    #[test]
    fn unclosed_paren() {
        assert_eq!(
            parse("(42"),
            Err(at(expected("',' or ')'", Token::Eof), 1, 4))
        );
    }

    #[test]
    fn wrong_token_instead_of_closing_paren() {
        assert_eq!(
            parse("(42 42"),
            Err(at(expected("',' or ')'", Token::Int(42)), 1, 5))
        );
    }

    #[test]
    fn extra_closing_paren() {
        assert_eq!(
            parse("42)"),
            Err(at(ParseErrorKind::Unexpected(Token::RParen), 1, 3))
        );
    }

    #[test]
    fn trailing_tokens() {
        assert_eq!(
            parse("1 2"),
            Err(at(ParseErrorKind::Unexpected(Token::Int(2)), 1, 3))
        );
    }

    #[test]
    fn empty_parens() {
        assert_eq!(
            parse("()"),
            Err(at(expected("expression", Token::RParen), 1, 2))
        );
    }

    #[test]
    fn missing_right_operand() {
        assert_eq!(
            parse("1 +"),
            Err(at(expected("expression", Token::Eof), 1, 4))
        );
    }

    #[test]
    fn missing_left_operand() {
        assert_eq!(
            parse("/ 2"),
            Err(at(expected("expression", Token::Slash), 1, 1))
        );
    }

    #[test]
    fn unary_minus_without_operand() {
        assert_eq!(
            parse("-"),
            Err(at(expected("expression", Token::Eof), 1, 2))
        );
    }

    #[test]
    fn literal_too_large() {
        assert_eq!(
            parse("9223372036854775808"),
            Err(at(ParseErrorKind::IntegerTooLarge, 1, 1))
        );
    }

    #[test]
    fn min_value_literal_in_parens_is_too_large() {
        assert_eq!(
            parse("-(9223372036854775808)"),
            Err(at(ParseErrorKind::IntegerTooLarge, 1, 3))
        );
    }

    #[test]
    fn unclosed_call() {
        assert_eq!(
            parse("f(1"),
            Err(at(expected("',' or ')'", Token::Eof), 1, 4))
        );
    }

    #[test]
    fn call_arguments_without_comma() {
        assert_eq!(
            parse("f(1 2)"),
            Err(at(expected("',' or ')'", Token::Int(2)), 1, 5))
        );
    }

    #[test]
    fn trailing_commas() {
        for (with, without) in [
            ("f(1, 2,)", "f(1, 2)"),
            ("[1, 2,]", "[1, 2]"),
            ("(1, 2,)", "(1, 2)"),
            ("P { x: 1, }", "P { x: 1 }"),
            (
                "match x { (a, _,) => E::A(a,), }",
                "match x { (a, _) => E::A(a) }",
            ),
        ] {
            assert_eq!(parse(with), parse(without));
        }
        for (with, without) in [
            (
                "struct S<T,> { x: [T], } enum E { A(int, str,), B, }",
                "struct S<T> { x: [T] } enum E { A(int, str), B }",
            ),
            (
                "fn f<T: Eq,>(a: T, b: (int, fn(int,) -> int,),) -> O<int,> { a }",
                "fn f<T: Eq>(a: T, b: (int, fn(int) -> int)) -> O<int> { a }",
            ),
            ("impl P { fn m(self,) {} }", "impl P { fn m(self) {} }"),
        ] {
            assert_eq!(
                parse_program(with).map(|p| p.stmts),
                parse_program(without).map(|p| p.stmts)
            );
        }
    }

    #[test]
    fn call_double_comma() {
        assert_eq!(
            parse("f(1,,)"),
            Err(at(expected("expression", Token::Comma), 1, 5))
        );
        assert_eq!(
            parse("f(,)"),
            Err(at(expected("expression", Token::Comma), 1, 3))
        );
    }

    #[test]
    fn let_without_name() {
        assert_eq!(
            parse_program("let = 1;"),
            Err(at(expected("pattern", Token::Eq), 1, 5))
        );
        assert_eq!(
            parse_program("let mut = 1;"),
            Err(at(expected("variable name after 'mut'", Token::Eq), 1, 9))
        );
    }

    #[test]
    fn missing_semicolon_between_expressions() {
        assert_eq!(
            parse_program("1 2;"),
            Err(at(ParseErrorKind::Unexpected(Token::Int(2)), 1, 3))
        );
    }

    #[test]
    fn let_without_eq() {
        assert_eq!(
            parse_program("let x 1;"),
            Err(at(expected("'='", Token::Int(1)), 1, 7))
        );
    }

    #[test]
    fn let_without_semicolon() {
        assert_eq!(
            parse_program("let x = 1"),
            Err(at(expected("';'", Token::Eof), 1, 10))
        );
    }

    #[test]
    fn let_after_expression() {
        assert_eq!(
            parse_program("1 let x = 2;"),
            Err(at(ParseErrorKind::Unexpected(Token::Let), 1, 3))
        );
    }

    #[test]
    fn chained_comparison() {
        assert_eq!(
            parse("1 < 2 < 3"),
            Err(at(ParseErrorKind::Unexpected(Token::Lt), 1, 7))
        );
    }

    #[test]
    fn missing_right_operand_of_or() {
        assert_eq!(
            parse("true ||"),
            Err(at(expected("expression", Token::Eof), 1, 8))
        );
    }

    #[test]
    fn unclosed_block() {
        assert_eq!(parse("{ 1"), Err(at(expected("'}'", Token::Eof), 1, 4)));
    }

    #[test]
    fn block_with_two_expressions() {
        assert_eq!(
            parse("{ 1 2 }"),
            Err(at(expected("'}'", Token::Int(2)), 1, 5))
        );
    }

    #[test]
    fn stray_closing_brace() {
        assert_eq!(
            parse_program("1; }"),
            Err(at(ParseErrorKind::Unexpected(Token::RBrace), 1, 4))
        );
    }

    #[test]
    fn if_without_braces() {
        assert_eq!(
            parse("if true 1"),
            Err(at(expected("'{'", Token::Int(1)), 1, 9))
        );
    }

    #[test]
    fn else_without_braces() {
        assert_eq!(
            parse("if true { 1 } else 2"),
            Err(at(
                expected("'{' or 'if' after 'else'", Token::Int(2)),
                1,
                20
            ))
        );
    }

    #[test]
    fn if_without_condition() {
        assert_eq!(
            parse("if { 1 }"),
            Err(at(expected("'{'", Token::Eof), 1, 9))
        );
    }

    #[test]
    fn assignment_to_non_variable() {
        assert_eq!(
            parse_program("1 = 2;"),
            Err(at(ParseErrorKind::Unexpected(Token::Eq), 1, 3))
        );
        assert_eq!(
            parse_program("[1, 2][0] = 3;"),
            Err(at(ParseErrorKind::Unexpected(Token::Eq), 1, 11))
        );
        assert_eq!(
            parse_program("{ 1 = 2; }"),
            Err(at(ParseErrorKind::Unexpected(Token::Eq), 1, 5))
        );
        assert_eq!(
            parse_program("1 += 2;"),
            Err(at(ParseErrorKind::Unexpected(Token::PlusEq), 1, 3))
        );
        assert_eq!(
            parse_program("[1][0] -= 1;"),
            Err(at(ParseErrorKind::Unexpected(Token::MinusEq), 1, 8))
        );
    }

    #[test]
    fn while_without_braces() {
        assert_eq!(
            parse("while true 1"),
            Err(at(expected("'{'", Token::Int(1)), 1, 12))
        );
    }

    #[test]
    fn nested_declarations() {
        let program = parse_program(
            "fn f() {} struct S {} \
             { fn g() {} let v = S {}; f(); { g(); fn f() {} } struct S {} impl S {} g; } \
             fn h(f: int) { fn k() { f(); } f; }",
        )
        .unwrap();
        let names: Vec<_> = (program.stmts.iter())
            .map(|stmt| match stmt {
                Stmt::Fn(decl) => decl.name.clone(),
                Stmt::Struct(decl) => decl.name.clone(),
                Stmt::Impl(decl) => format!("impl {}", decl.name),
                stmt => format!("{stmt:?}"),
            })
            .collect();
        let block = "Expr(Expr { kind: Block(";
        assert!(names[2].contains(block), "{names:?}");
        assert_eq!(
            [&names[..2], &names[3..]].concat(),
            ["f", "S", "h", "g#1", "f#3", "S#2", "impl S#2", "k#4"]
        );
        let calls = ["Struct { name: \"S#2\"", "Var(\"f\")", "Var(\"g#1\")"];
        for call in calls {
            assert!(names[2].contains(call), "{call} in {}", names[2]);
        }
        let h = format!("{:?}", program.stmts[3]);
        assert!(h.contains("Var(\"f\")"), "{h}");
        let k = format!("{:?}", program.stmts[8]);
        assert!(k.contains("Var(\"f\")"), "{k}");
    }

    #[test]
    fn function_without_name() {
        assert_eq!(
            parse_program("fn (a: int) {}"),
            Err(at(
                expected("function name after 'fn'", Token::LParen),
                1,
                4
            ))
        );
    }

    #[test]
    fn parameter_must_be_name() {
        assert_eq!(
            parse_program("fn f(1) {}"),
            Err(at(expected("parameter name", Token::Int(1)), 1, 6))
        );
    }

    #[test]
    fn function_without_braces() {
        assert_eq!(
            parse_program("fn f() 1"),
            Err(at(expected("'{'", Token::Int(1)), 1, 8))
        );
    }

    #[test]
    fn try_operator() {
        let try_ = |operand: Expr| ExprKind::Try(Box::new(operand)).at(NO_POS);
        let Ok(Expr {
            kind: ExprKind::Closure { body, .. },
            ..
        }) = parse("|| m.get(k)?[0].len() + -f(x)??")
        else {
            panic!("expected a closure");
        };
        let get = accessed(var("m"), vec![method("get", vec![var("k")])]);
        let len = accessed(
            try_(get),
            vec![Access::Index(int(0)), method("len", vec![])],
        );
        let call = try_(try_(call("f", vec![var("x")])));
        assert_eq!(*body, bin(Add, len, neg(call)));
        let ExprKind::Closure { body, .. } = parse_located("|| {\n  x? }").kind else {
            panic!("expected a closure");
        };
        let ExprKind::Block(block) = body.kind else {
            panic!("expected a block");
        };
        assert_eq!(
            block.expr.map(|e| e.pos),
            Some(Pos {
                file: 0,
                line: 2,
                col: 4
            })
        );
    }

    #[test]
    fn floats() {
        let float = |x| ExprKind::Float(x).at(NO_POS);
        assert_eq!(parse("-1.5 + x"), Ok(bin(Add, neg(float(1.5)), var("x"))));
        assert_eq!(parse_type("float"), Ok(Type::Float));
    }

    #[test]
    fn float_patterns() {
        for (input, col) in [
            ("match x { 1.5 => 1 }", 11),
            ("match x { -1.5 => 1 }", 12),
            ("match x { 1..2.5 => 1 }", 14),
        ] {
            let error = format!("1:{col}: a float cannot be a pattern");
            assert_eq!(errors(input)[0], error, "{input}");
        }
    }

    #[test]
    fn try_outside_function() {
        assert_eq!(
            errors("let a = x?; fn f() {} { y? }; fn g() -> Option<int> { z? }"),
            [
                "1:10: '?' outside of a function",
                "1:26: '?' outside of a function",
            ]
        );
    }

    #[test]
    fn return_outside_function() {
        assert_eq!(
            parse_program("return 1"),
            Err(at(ParseErrorKind::ReturnOutsideFn, 1, 1))
        );
    }

    #[test]
    fn return_in_top_level_block() {
        assert_eq!(
            parse_program("fn f() {} { return; }"),
            Err(at(ParseErrorKind::ReturnOutsideFn, 1, 13))
        );
    }

    #[test]
    fn break_outside_loop() {
        assert_eq!(
            parse_program("break;"),
            Err(at(ParseErrorKind::BreakOutsideLoop, 1, 1))
        );
        assert_eq!(
            parse_program("while x {} { continue; }"),
            Err(at(ParseErrorKind::ContinueOutsideLoop, 1, 14))
        );
    }

    #[test]
    fn break_in_function_outside_loop() {
        assert_eq!(
            parse_program("fn f() { break; }"),
            Err(at(ParseErrorKind::BreakOutsideLoop, 1, 10))
        );
    }

    #[test]
    fn parameter_needs_type() {
        assert_eq!(
            parse_program("fn f(a) {}"),
            Err(at(expected("':'", Token::RParen), 1, 7))
        );
        assert_eq!(
            parse_program("fn f(a: 1) {}"),
            Err(at(expected("type", Token::Int(1)), 1, 9))
        );
    }

    #[test]
    fn mut_parameter_needs_name() {
        assert_eq!(
            parse_program("fn f(mut: int) {}"),
            Err(at(expected("parameter name", Token::Colon), 1, 9))
        );
    }

    #[test]
    fn return_type_after_arrow() {
        assert_eq!(
            parse_program("fn f() -> {}"),
            Err(at(expected("type", Token::LBrace), 1, 11))
        );
    }

    #[test]
    fn several_errors() {
        assert_eq!(
            errors("let x = ;\nlet y = 1 +;\nx = (2;"),
            [
                "1:9: expected expression, found ';'",
                "2:12: expected expression, found ';'",
                "3:7: expected ',' or ')', found ';'"
            ]
        );
        assert_eq!(
            errors("fn f(a) { 1 }\nfn g() -> int { 1 2 }\nf(1"),
            [
                "1:7: expected ':', found ')'",
                "2:19: expected '}', found '2'",
                "3:4: expected ',' or ')', found end of input"
            ]
        );
    }

    #[test]
    fn errors_inside_blocks() {
        assert_eq!(
            errors("fn f() { let a = ; return 1; }\nwhile true { 1 + ; break; }\nbreak;"),
            [
                "1:18: expected expression, found ';'",
                "2:18: expected expression, found ';'",
                "3:1: 'break' outside of a loop"
            ]
        );
    }

    #[test]
    fn recovery_skips_nested_braces() {
        assert_eq!(
            errors("fn (a: int) { if a { 1 } }\nlet x 2;\n) ) 1;"),
            [
                "1:4: expected function name after 'fn', found '('",
                "2:7: expected '=', found '2'",
                "3:1: expected expression, found ')'"
            ]
        );
    }

    #[test]
    fn recovery_closes_the_braces_of_the_statement() {
        for (input, error) in [
            ("match x { 1.5 => 1 }", "1:11: a float cannot be a pattern"),
            (
                "match x { 1.5 => { 1; 2 }, _ => 3 }",
                "1:11: a float cannot be a pattern",
            ),
            (
                "fn f() { match x { 1.5 => 1 } }",
                "1:20: a float cannot be a pattern",
            ),
            (
                "match x { 1.5 => fn(a: int) { a }, _ => 3 }",
                "1:11: a float cannot be a pattern",
            ),
            (
                "f(match x { 1.5 => 1 }, 2);",
                "1:13: a float cannot be a pattern",
            ),
            (
                "struct P { x: int; y: int; }",
                "1:18: expected ',' or '}', found ';'",
            ),
            (
                "struct P { x int, f: fn(int) -> int }",
                "1:14: expected ':', found 'int'",
            ),
        ] {
            assert_eq!(errors(input), [error], "{input}");
        }
    }

    #[test]
    fn recovery_goes_on_after_the_closing_brace() {
        assert_eq!(
            errors("match x { 1.5 => 1 }\ny = ;\nlet a = match x { 1.5 => 1 };\ny = ;"),
            [
                "1:11: a float cannot be a pattern",
                "2:5: expected expression, found ';'",
                "3:19: a float cannot be a pattern",
                "4:5: expected expression, found ';'"
            ]
        );
        assert_eq!(
            errors("fn f() { match x { 1.5 => 1 } y = ; }\nbreak;"),
            [
                "1:20: a float cannot be a pattern",
                "1:35: expected expression, found ';'",
                "2:1: 'break' outside of a loop"
            ]
        );
    }

    #[test]
    fn recovery_from_an_unclosed_brace_stops_at_let() {
        assert_eq!(
            errors("x = P { a: 1;\nlet y = ;"),
            [
                "1:13: expected ',' or '}', found ';'",
                "2:9: expected expression, found ';'"
            ]
        );
    }

    #[test]
    fn unclosed_block_is_reported_once() {
        assert_eq!(
            errors("fn f() { while true { if x { 1"),
            ["1:31: expected '}', found end of input"]
        );
    }

    #[test]
    fn nesting_up_to_the_limit() {
        on_big_stack(|| {
            assert_eq!(parse(&parens(MAX_DEPTH - 1)), Ok(int(1)));
            assert!(parse_program(&format!("{}1", "-".repeat(MAX_DEPTH - 1))).is_ok());
            assert!(
                parse_program(&format!(
                    "{}{}",
                    "{".repeat(MAX_DEPTH),
                    "}".repeat(MAX_DEPTH)
                ))
                .is_ok()
            );
            let ty = format!("{}int{}", "fn(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
            assert!(parse_type(&ty).is_ok());
        });
    }

    #[test]
    fn nesting_too_deep() {
        on_big_stack(|| {
            assert_eq!(
                parse(&parens(MAX_DEPTH)),
                Err(at(ParseErrorKind::TooDeep, 1, 257))
            );
            assert_eq!(
                parse_program(&format!(
                    "{}{}",
                    "{".repeat(MAX_DEPTH + 1),
                    "}".repeat(MAX_DEPTH + 1)
                )),
                Err(at(ParseErrorKind::TooDeep, 1, 257))
            );
            let ty = format!(
                "{}int{}",
                "fn(".repeat(MAX_DEPTH + 1),
                ")".repeat(MAX_DEPTH + 1)
            );
            assert_eq!(parse_type(&ty), Err(at(ParseErrorKind::TooDeep, 1, 771)));
            assert_eq!(
                parse_program(&format!(
                    "{}{}",
                    "fn f() { ".repeat(MAX_DEPTH + 1),
                    "}".repeat(MAX_DEPTH + 1)
                )),
                Err(at(ParseErrorKind::TooDeep, 1, 9 * MAX_DEPTH + 10))
            );
            let pattern = format!("{}_{}", "(".repeat(1000), ")".repeat(1000));
            assert_eq!(
                parse(&format!("match 1 {{ {pattern} => 1 }}")),
                Err(at(ParseErrorKind::TooDeep, 1, 11 + MAX_DEPTH - 1))
            );
            assert_eq!(
                parse(&format!("f{}", "()".repeat(MAX_DEPTH + 1))),
                Err(at(ParseErrorKind::TooDeep, 1, 514))
            );
        });
    }

    #[test]
    fn recovery_after_too_deep() {
        on_big_stack(|| {
            assert_eq!(
                errors(&format!("{};\nlet x = ;\n(1)", parens(1000))),
                [
                    "1:257: nesting is too deep, the limit is 256",
                    "2:9: expected expression, found ';'"
                ]
            );
            let ty = format!("{}int{}", "fn(".repeat(1000), ")".repeat(1000));
            assert_eq!(
                errors(&format!("fn f(a: {ty}) {{}}\nlet x = ;")),
                [
                    "1:779: nesting is too deep, the limit is 256",
                    "2:9: expected expression, found ';'"
                ]
            );
        });
    }

    #[test]
    fn unclosed_array() {
        assert_eq!(
            parse("[1, 2"),
            Err(at(expected("',' or ']'", Token::Eof), 1, 6))
        );
        assert_eq!(
            parse("[1 2]"),
            Err(at(expected("',' or ']'", Token::Int(2)), 1, 4))
        );
        assert_eq!(parse("a[0"), Err(at(expected("']'", Token::Eof), 1, 4)));
        assert_eq!(
            parse_type("[int"),
            Err(at(expected("']'", Token::Eof), 1, 5))
        );
    }

    #[test]
    fn recovery_skips_brackets() {
        assert_eq!(
            errors("let a = ) [1; 2];\nlet b = ;"),
            [
                "1:9: expected expression, found ')'",
                "2:9: expected expression, found ';'"
            ]
        );
    }

    #[test]
    fn let_with_bad_type() {
        assert_eq!(
            parse_program("let a: = 1;"),
            Err(at(expected("type", Token::Eq), 1, 8))
        );
        assert_eq!(
            parse_program("let a: int 1;"),
            Err(at(expected("'='", Token::Int(1)), 1, 12))
        );
    }

    #[test]
    fn bad_slices() {
        assert_eq!(
            parse("a[1..2..3]"),
            Err(at(expected("']'", Token::DotDot), 1, 7))
        );
        assert_eq!(
            parse("a[1.."),
            Err(at(expected("expression", Token::Eof), 1, 6))
        );
        assert_eq!(
            parse("a[..1..2]"),
            Err(at(expected("']'", Token::DotDot), 1, 6))
        );
    }

    #[test]
    fn range_errors() {
        assert_eq!(
            parse_program("let r = 0..1..2;"),
            Err(at(expected("';'", Token::DotDot), 1, 13))
        );
        assert_eq!(
            parse_program("let r = 0..;"),
            Err(at(expected("expression", Token::Semicolon), 1, 12))
        );
        assert_eq!(
            parse_program("let r = ..1;"),
            Err(at(expected("expression", Token::DotDot), 1, 9))
        );
    }

    #[test]
    fn for_needs_both_bounds() {
        assert_eq!(
            parse("for i in ..3 {}"),
            Err(at(expected("expression", Token::DotDot), 1, 10))
        );
        assert_eq!(
            parse("for i in 0.. {}"),
            Err(at(expected("end of range", Token::LBrace), 1, 14))
        );
    }

    #[test]
    fn bad_for_header() {
        assert_eq!(
            parse("for 0..3 {}"),
            Err(at(expected("'in'", Token::LBrace), 1, 10))
        );
        assert_eq!(
            parse("for i 0..3 {}"),
            Err(at(expected("'in'", Token::Int(0)), 1, 7))
        );
        assert_eq!(
            parse("for i in 0..3"),
            Err(at(expected("'{'", Token::Eof), 1, 14))
        );
        assert_eq!(
            parse_program("let in = 1;"),
            Err(at(expected("pattern", Token::In), 1, 5))
        );
    }

    #[test]
    fn break_in_for_bounds_is_outside_the_loop() {
        assert_eq!(
            parse_program("for i in 0..break {}"),
            Err(at(ParseErrorKind::BreakOutsideLoop, 1, 13))
        );
    }

    #[test]
    fn struct_declaration_errors() {
        assert_eq!(
            parse_program("struct {}"),
            Err(at(
                expected("struct name after 'struct'", Token::LBrace),
                1,
                8
            ))
        );
        assert_eq!(
            parse_program("struct S ( x: int )"),
            Err(at(expected("'{'", Token::LParen), 1, 10))
        );
        assert_eq!(
            parse_program("struct S { x }"),
            Err(at(expected("':'", Token::RBrace), 1, 14))
        );
        assert_eq!(
            parse_program("struct S { x: int"),
            Err(at(expected("',' or '}'", Token::Eof), 1, 18))
        );
    }

    #[test]
    fn recovery_stops_at_struct() {
        assert_eq!(
            errors("let x = 1 struct {}"),
            [
                "1:11: expected ';', found 'struct'",
                "1:18: expected struct name after 'struct', found '{'"
            ]
        );
    }

    #[test]
    fn struct_literal_errors() {
        assert_eq!(
            parse_program("P { x: 1;"),
            Err(at(expected("',' or '}'", Token::Semicolon), 1, 9))
        );
        assert_eq!(errors("P { 1 }"), ["1:5: expected field name, found '1'"]);
        assert_eq!(
            parse_program("if p == P { x: 1 } {}"),
            Err(at(expected("'}'", Token::Colon), 1, 14))
        );
        // `..p` comes last, with no comma after it.
        assert_eq!(errors("P { ..p, x: 1 }")[0], "1:8: expected '}', found ','");
        assert_eq!(
            parse_program("P { .. }"),
            Err(at(expected("expression", Token::RBrace), 1, 8))
        );
    }

    #[test]
    fn field_errors() {
        assert_eq!(
            parse_program("p."),
            Err(at(expected("field name after '.'", Token::Eof), 1, 3))
        );
        assert_eq!(
            parse_program("p.true;"),
            Err(at(expected("field name after '.'", Token::True), 1, 3))
        );
    }

    #[test]
    fn impl_errors() {
        assert_eq!(
            parse_program("impl {}"),
            Err(at(
                expected("type or trait name after 'impl'", Token::LBrace),
                1,
                6
            ))
        );
        assert_eq!(
            parse_program("impl P { fn f(x: int, self) {} }"),
            Err(at(expected("parameter name", Token::SelfValue), 1, 23))
        );
        assert_eq!(
            parse_program("impl P { fn f() { self } }"),
            Err(at(ParseErrorKind::SelfOutsideMethod, 1, 19))
        );
        assert_eq!(
            parse_program("impl P { fn f(self) {}"),
            Err(at(expected("'fn' or '}'", Token::Eof), 1, 23))
        );
        assert_eq!(
            errors("impl P { let x = 1; fn (self) {} fn f(self) { 1 + } }\nlet y = ;"),
            [
                "1:10: expected 'fn' or '}', found 'let'",
                "1:24: expected function name after 'fn', found '('",
                "1:51: expected expression, found '}'",
                "2:9: expected expression, found ';'"
            ]
        );
    }

    #[test]
    fn self_outside_method() {
        assert_eq!(
            parse_program("self;"),
            Err(at(ParseErrorKind::SelfOutsideMethod, 1, 1))
        );
        assert_eq!(
            parse_program("impl P { fn f(self) {} } fn g() { self }"),
            Err(at(ParseErrorKind::SelfOutsideMethod, 1, 35))
        );
    }

    #[test]
    fn method_call_errors() {
        assert_eq!(
            parse_program("p.f(1;"),
            Err(at(expected("',' or ')'", Token::Semicolon), 1, 6))
        );
        assert_eq!(
            parse_program("p.f() = 1;"),
            Err(at(ParseErrorKind::Unexpected(Token::Eq), 1, 7))
        );
        assert_eq!(
            parse_program("p.f() += 1;"),
            Err(at(ParseErrorKind::Unexpected(Token::PlusEq), 1, 7))
        );
    }

    #[test]
    fn qualified_name_errors() {
        assert_eq!(
            parse("P::1"),
            Err(at(expected("name after '::'", Token::Int(1)), 1, 4))
        );
        assert_eq!(
            parse_program("P::f = 1;"),
            Err(at(ParseErrorKind::Unexpected(Token::Eq), 1, 6))
        );
    }

    #[test]
    fn reference_errors() {
        assert_eq!(
            parse_program("impl P { fn f(mut &mut self) {} }"),
            Err(at(expected("parameter name", Token::Amp), 1, 19))
        );
        assert_eq!(
            parse_program("let f: fn() -> &int = g;"),
            Err(at(ParseErrorKind::MisplacedRef, 1, 16))
        );
        assert_eq!(
            parse_program("let f = |x: &int| -> &int { x };"),
            Err(at(ParseErrorKind::MisplacedRef, 1, 22))
        );
        assert_eq!(
            parse_program("let a: [&mut int] = [];"),
            Err(at(ParseErrorKind::MisplacedRef, 1, 9))
        );
        assert_eq!(
            parse_program("fn f(x: &mut &mut int) {}"),
            Err(at(ParseErrorKind::MisplacedRef, 1, 14))
        );
    }

    #[test]
    fn generic_declaration_errors() {
        assert_eq!(
            errors("enum E<T, T> { A }")[0],
            "1:11: type parameter T is declared twice"
        );
        assert_eq!(
            errors("impl<T> P<T> { fn f<U, T>() {} }")[0],
            "1:24: type parameter T is declared twice"
        );
        assert_eq!(
            errors("fn f<1>() {}")[0],
            "1:6: expected type parameter name, found '1'"
        );
        assert_eq!(
            errors("struct S<T { x: T }")[0],
            "1:12: expected ',' or '>', found '{'"
        );
        assert_eq!(
            errors("fn f() -> O<int { 1 }")[0],
            "1:17: expected ',' or '>', found '{'"
        );
        assert_eq!(
            errors("impl<T> {}")[0],
            "1:9: expected type or trait name after 'impl', found '{'"
        );
        assert_eq!(
            errors("fn f<T: 1>() {}")[0],
            "1:9: expected bound, found '1'"
        );
    }

    #[test]
    fn self_type_errors() {
        assert_eq!(
            errors("fn f() -> Self { 1 }")[0],
            "1:11: 'Self' outside of an impl block"
        );
        assert_eq!(
            errors("impl P {} Self::new()")[0],
            "1:11: 'Self' outside of an impl block"
        );
        assert_eq!(
            errors("impl P { fn f(self) { let s = Self; } }")[0],
            "1:35: expected '::' or '{' after 'Self', found ';'"
        );
        assert_eq!(
            errors("impl Self {}")[0],
            "1:6: expected type or trait name after 'impl', found 'Self'"
        );
        assert_eq!(
            errors("let Self = 1;")[0],
            "1:5: expected pattern, found 'Self'"
        );
    }

    #[test]
    fn enum_declaration_errors() {
        assert_eq!(
            parse_program("enum {}"),
            Err(at(expected("enum name after 'enum'", Token::LBrace), 1, 6))
        );
        // Recovery reports the closing '}' as well, as after any error in a
        // declaration.
        assert_eq!(
            errors("enum E { A() }")[0],
            "1:12: expected type, found ')'"
        );
        assert_eq!(
            parse_program("enum E { A(int"),
            Err(at(expected("',' or ')'", Token::Eof), 1, 15))
        );
        assert_eq!(
            errors("enum E { A {} }")[0],
            "1:13: expected field name, found '}'"
        );
        assert_eq!(
            errors("enum E { A { x } }")[0],
            "1:16: expected ':', found '}'"
        );
    }

    #[test]
    fn match_errors() {
        // Recovery skips to the next statement, so it also reports the `}`
        // that closes `match`.
        assert_eq!(
            errors("match x { _ @ 1 => 1 }")[0],
            "1:13: expected '=>', found '@'"
        );
        assert_eq!(
            errors("match x { n @ => 1 }")[0],
            "1:15: expected pattern, found '=>'"
        );
        assert_eq!(
            errors("match x { 1 + 1 => 2 }")[0],
            "1:13: expected '=>', found '+'"
        );
        assert_eq!(
            errors("match x { 1 => 1 2 => 2 }")[0],
            "1:18: expected ',' or '}', found '2'"
        );
        assert_eq!(
            errors("match x { | A => 1 }")[0],
            "1:11: expected pattern, found '|'"
        );
        assert_eq!(
            errors("match x { A | => 1 }")[0],
            "1:15: expected pattern, found '=>'"
        );
        assert_eq!(
            errors("match x { m if m == P {} => 1 }")[0],
            "1:23: expected '=>', found '{'"
        );
        assert_eq!(
            errors("match x { - y => 1 }")[0],
            "1:13: expected integer after '-', found 'y'"
        );
        assert_eq!(
            errors("match x { 9223372036854775808 => 1 }")[0],
            "1:11: integer literal is too large"
        );
        assert_eq!(
            errors("match x { [] => 1 }")[0],
            "1:11: expected pattern, found '['"
        );
        assert_eq!(
            errors("match P { x: 1 } { _ => 1 }")[0],
            "1:12: expected '=>', found ':'"
        );
    }

    #[test]
    fn let_pattern_errors() {
        assert_eq!(
            errors("if let = 1 {}")[0],
            "1:8: expected pattern, found '='"
        );
        assert_eq!(errors("if let 1 {}")[0], "1:10: expected '=', found '{'");
        assert_eq!(
            errors("while let x = P { a: 1 } {}")[0],
            "1:20: expected '}', found ':'"
        );
    }

    #[test]
    fn struct_pattern_errors() {
        assert_eq!(
            errors("match p { P { .., x } => 1 }")[0],
            "1:17: expected '}', found ','"
        );
        assert_eq!(
            errors("match p { P { x y } => 1 }")[0],
            "1:17: expected ',' or '}', found 'y'"
        );
        assert_eq!(
            errors("match p { P { 0 } => 1 }")[0],
            "1:15: expected field name, found '0'"
        );
    }

    #[test]
    fn range_pattern_errors() {
        assert_eq!(
            errors("match x { 5..=1 => 1 }")[0],
            "1:11: range pattern matches no value"
        );
        assert_eq!(
            errors("match x { 5..5 => 1 }")[0],
            "1:11: range pattern matches no value"
        );
        assert_eq!(
            errors("match x { .. => 1 }")[0],
            "1:14: expected end of range, found '=>'"
        );
        assert_eq!(
            errors("match x { 1..= => 1 }")[0],
            "1:16: expected end of range, found '=>'"
        );
        assert_eq!(
            errors("match x { 1..=n => 1 }")[0],
            "1:15: expected end of range, found 'n'"
        );
        assert_eq!(
            errors("match x { 1..-y => 1 }")[0],
            "1:15: expected integer after '-', found 'y'"
        );
        assert_eq!(
            errors("match x { 1..9223372036854775808 => 1 }")[0],
            "1:14: integer literal is too large"
        );
    }

    #[test]
    fn tuple_errors() {
        assert_eq!(
            parse("(1,,)"),
            Err(at(expected("expression", Token::Comma), 1, 4))
        );
        assert_eq!(
            parse_type("(int, str,,)"),
            Err(at(expected("type", Token::Comma), 1, 11))
        );
        assert_eq!(
            parse("(,)"),
            Err(at(expected("expression", Token::Comma), 1, 2))
        );
        assert_eq!(
            parse_program("let (mut _, b) = t;"),
            Err(at(
                expected("variable name after 'mut'", Token::Ident("_".to_string())),
                1,
                10
            ))
        );
        assert_eq!(
            errors("match x { mut 1 => 1 }")[0],
            "1:15: expected variable name after 'mut', found '1'"
        );
        assert_eq!(
            parse("for (a, b in x {}"),
            Err(at(expected("',' or ')'", Token::In), 1, 11))
        );
    }

    #[test]
    fn closure_errors() {
        assert_eq!(errors("|x:| x")[0], "1:4: expected type, found '|'");
        assert_eq!(
            errors("|x: int x")[0],
            "1:9: expected ',' or '|', found 'x'"
        );
        assert_eq!(
            errors("|x: int| -> int x")[0],
            "1:17: expected '{', found 'x'"
        );
        assert_eq!(
            errors("while c { || { break; }; }")[0],
            "1:16: 'break' outside of a loop"
        );
    }

    #[test]
    fn traits() {
        let program = parse_program(
            "trait Shape { fn area(&self) -> int; fn best(self, other: Self) -> Self; }
             impl<T: Shape + Ord> Shape for Stack<T> { fn area(&self) -> int { 1 } }",
        )
        .unwrap();
        let [Stmt::Trait(shape), Stmt::Impl(stack)] = &program.stmts[..] else {
            panic!("expected a trait and an impl");
        };
        let param = |name: &str, bounds| Type::Param {
            name: name.to_string(),
            bounds,
        };
        let of_shape = Bound::Trait("Shape".to_string());
        let itself = param("Self", vec![of_shape.clone()]);
        let methods: Vec<_> = (shape.methods.iter())
            .map(|m| (m.name.as_str(), m.ty.clone()))
            .collect();
        let method = |params, ret| Type::Fn {
            params,
            ret: Box::new(ret),
            mutable: false,
        };
        let by_ref = Type::Ref {
            target: Box::new(itself.clone()),
            mutable: false,
        };
        assert_eq!(
            methods,
            [
                ("area", method(vec![by_ref], Type::Int)),
                ("best", method(vec![itself.clone(), itself.clone()], itself))
            ]
        );
        assert_eq!(stack.of.as_deref(), Some("Shape"));
        assert_eq!(stack.name, "Stack");
        let t = param("T", vec![of_shape, Bound::Ord]);
        assert_eq!(stack.ty, Type::Named("Stack".to_string(), vec![t]));
        let names: Vec<_> = (program.trait_names.iter())
            .map(|(name, pos)| (name.as_str(), pos.line, pos.col))
            .collect();
        assert_eq!(names, [("Shape", 2, 22), ("Shape", 2, 35)]);
    }

    #[test]
    fn bounds_of_traits() {
        let program = parse_program("trait A {} trait B: Ord + A + Eq {}").unwrap();
        let needs: Vec<_> = (program.stmts.iter())
            .map(|stmt| match stmt {
                Stmt::Trait(decl) => decl.needs.clone(),
                _ => panic!("expected a trait"),
            })
            .collect();
        let a = Bound::Trait("A".to_string());
        assert_eq!(needs, [vec![], vec![Bound::Ord, a, Bound::Eq]]);
        assert_eq!(program.trait_names.len(), 1);
        assert_eq!(
            errors("trait A: {} trait B: Ord + {}"),
            [
                "1:10: expected bound, found '{'",
                "1:28: expected bound, found '{'"
            ]
        );
    }

    #[test]
    fn default_methods() {
        let program =
            parse_program("trait A { fn a(self); fn b(&self, n: int) -> int { n } }").unwrap();
        let [Stmt::Trait(decl)] = &program.stmts[..] else {
            panic!("expected a trait");
        };
        assert_eq!(decl.methods[0].default, None);
        let default = decl.methods[1].default.as_ref().unwrap();
        assert_eq!(default.ty(), decl.methods[1].ty);
        assert!(default.is_method());
        let names: Vec<_> = program.defaults().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["A::b"]);
        assert!(program.functions().is_empty());
    }

    #[test]
    fn impl_for_builtin_types() {
        for (ty, name) in [
            ("int", "int"),
            ("Range", "Range"),
            ("[T]", "[]"),
            ("[[int]]", "[]"),
            ("Map<str, T>", "Map"),
        ] {
            let input = format!("impl<T> A for {ty} {{ fn a(self) -> Self {{ Self::a(self) }} }}");
            let program = parse_program(&input).unwrap();
            let [Stmt::Impl(decl)] = &program.stmts[..] else {
                panic!("expected an impl");
            };
            assert_eq!((&*decl.name, &*decl.ty.to_string()), (name, ty));
            assert_eq!(decl.methods[0].params[0].ty, decl.ty);
            assert_eq!(decl.methods[0].ret, decl.ty);
        }
    }

    #[test]
    fn trait_errors() {
        for (input, expected) in [
            (
                "trait {}",
                vec!["1:7: expected trait name after 'trait', found '{'"],
            ),
            ("trait Into<T> {}", vec!["1:11: expected '{', found '<'"]),
            (
                "trait A { fn a(); fn b(x: int); fn c(self) { 1 } fn d(self) }",
                vec![
                    "1:16: expected 'self', found ')'",
                    "1:24: expected 'self', found 'x'",
                    "1:61: expected ';' or '{', found '}'",
                ],
            ),
            (
                "trait A { let x = 1; }",
                vec!["1:11: expected 'fn' or '}', found 'let'"],
            ),
            (
                "trait A { fn a(self) { Self::a(self); 1 + } fn b(self) { let Self::B = 1; } } self;",
                vec![
                    "1:24: 'Self' in a trait can only be a type",
                    "1:43: expected expression, found '}'",
                    "1:62: 'Self' in a trait can only be a type",
                    "1:79: 'self' outside of a method",
                ],
            ),
            (
                "impl A for {}",
                vec!["1:12: expected type name after 'for', found '{'"],
            ),
            (
                "impl A for &int { fn a(self) {} } impl A for Self {}",
                vec![
                    "1:12: expected type name after 'for', found '&'",
                    "1:46: expected type name after 'for', found 'Self'",
                ],
            ),
            (
                "impl int { fn a(self) {} } impl Map<int, int> {}",
                vec![
                    "1:6: int is a built-in type, only a trait can be implemented for it",
                    "1:33: Map is a built-in type, only a trait can be implemented for it",
                ],
            ),
            (
                "impl A for (int, P) {} impl A for fn(int) {} impl<T> A for T { fn a(self) {} }",
                vec![
                    "1:12: cannot implement a trait for (int, P)",
                    "1:35: cannot implement a trait for fn(int)",
                    "1:60: cannot implement a trait for T",
                ],
            ),
            (
                "impl A for int { fn a(self) { Self { x: 1 }; } fn b(self) { let Self { x } = 1; } }",
                vec![
                    "1:36: expected '::' after 'Self', found '{'",
                    "1:65: expected pattern, found 'Self'",
                ],
            ),
            (
                "fn f<T: A +>(x: T) {}",
                vec!["1:12: expected bound, found '>'"],
            ),
            (
                "let x = 1 trait {}",
                vec![
                    "1:11: expected ';', found 'trait'",
                    "1:17: expected trait name after 'trait', found '{'",
                ],
            ),
        ] {
            assert_eq!(errors(input), expected, "{input}");
        }
    }

    #[test]
    fn assignment_through_a_reference_after_a_block() {
        for block in [
            "{ f(); }",
            "if c { }",
            "if c { 1 } else { 2 }",
            "if let P::A = c { }",
            "while c { }",
            "while let P::A = c { }",
            "for i in 0..2 { }",
            "match c { _ => 1 }",
        ] {
            for assignment in ["*r = 1;", "*r *= { 2 } * 3;", "*f(|x| { x = 1; }).y += 1;"] {
                for around in ["", "fn g() { "] {
                    let end = if around.is_empty() { "" } else { " }" };
                    let input = format!("{around}{block} {assignment}{end}");
                    let split = format!("{around}{block}; {assignment}{end}");
                    let program = parse_program(&input);
                    assert!(program.is_ok(), "{input}");
                    assert_eq!(program, parse_program(&split), "{input}");
                }
            }
        }
    }

    #[test]
    fn product_with_a_block() {
        let product = bin(Mul, block(vec![], Some(int(2))), var("r"));
        assert_eq!(parse("{ 2 } * r"), Ok(product.clone()));
        let program = parse_program("{ 2 } * r; r = 1;").unwrap();
        assert_eq!(program.stmts[0], Stmt::Expr(product));
        // Not at the start of a statement.
        assert_eq!(errors("1 + { 2 } * r = 1;"), ["1:15: unexpected '='"]);
        assert_eq!(errors("{ 2 } / r = 1;"), ["1:11: unexpected '='"]);
    }

    #[test]
    fn test_declaration() {
        let program = parse_program("test \"a b\" { f(); } f(1)").unwrap();
        let [Stmt::Test(test)] = &program.stmts[..] else {
            panic!("expected a test");
        };
        let decl = &test.function;
        assert_eq!(test.fails, None);
        assert_eq!(decl.name, "a b");
        assert_eq!((decl.params.len(), &decl.ret), (0, &Type::Unit));
        assert_eq!(decl.body.stmts, [Stmt::Expr(call("f", vec![]))]);
        assert_eq!(program.expr, Some(call("f", vec![int(1)])));
    }

    #[test]
    fn test_that_fails() {
        let program = parse_program("test \"a\" fails \"b c\" {}").unwrap();
        let [Stmt::Test(test)] = &program.stmts[..] else {
            panic!("expected a test");
        };
        assert_eq!(test.function.name, "a");
        assert_eq!(test.fails.as_deref(), Some("b c"));
        let what = "expected error in quotes without '{}' after 'fails'";
        for (input, found) in [
            ("test \"a\" fails {}", "'{'"),
            ("test \"a\" fails b {}", "'b'"),
            ("test \"a\" fails \"{x}\" {}", "'\"{x }\"'"),
        ] {
            assert_eq!(errors(input), [format!("1:16: {what}, found {found}")]);
        }
    }

    #[test]
    fn test_is_a_name_elsewhere() {
        for input in [
            "let test = 1; test + 1",
            "let fails = 1; print(fails); test \"a\" { let fails = 2; }",
            "fn test(test: int) -> int { test } test(1)",
            "struct P { test: int } P { test: 1 }.test",
        ] {
            assert!(parse_program(input).is_ok(), "{input}");
        }
    }

    #[test]
    fn test_errors() {
        let in_block = "a test can only be at the top level of a file";
        for (input, expected) in [
            ("{ test \"a\" {} }", vec![format!("1:3: {in_block}")]),
            (
                "fn f() { test \"a\" {} }",
                vec![format!("1:10: {in_block}")],
            ),
            (
                "test \"a\" { test \"b\" {} }",
                vec![format!("1:12: {in_block}")],
            ),
            (
                "test \"{x}\" {} x",
                vec!["1:6: expected test name without '{}', found '\"{x }\"'".to_string()],
            ),
            (
                "test \"a\" f(); test \"b\" { ) }",
                vec![
                    "1:10: expected '{', found 'f'".to_string(),
                    "1:26: expected expression, found ')'".to_string(),
                ],
            ),
            (
                "f(1 test \"b\" { ) }",
                vec![
                    "1:5: expected ',' or ')', found 'test'".to_string(),
                    "1:16: expected expression, found ')'".to_string(),
                ],
            ),
        ] {
            assert_eq!(errors(input), expected, "{input}");
        }
    }
}
