use std::collections::HashMap;
use std::mem;
use std::rc::Rc;

use crate::ast::{
    Access, Arm, BinaryOp, Block, Condition, Expr, ExprKind, FnDecl, LogicalOp, PART, Param,
    Pattern, PatternKind, Program, Stmt, Target, TestDecl, Type, qualified_name,
};
use crate::checker::{Iteration, Method, Resolved};
use crate::chunk::{Bytecode, Chunk, Function, Op, Step, indexes};
use crate::lexer::Pos;
use crate::prelude::{
    APPEND_FILE, ARGS, ASSERT, CLOCK, EPRINT, EXISTS, EXIT, IS_DIR, LIST_DIR, MAKE_DIR, NOW,
    OPTION, PANIC, PRINT, RANDOM_SEED, READ_FILE, READ_LINE, REMOVE_DIR, REMOVE_FILE, RENAME,
    RESULT, SLEEP, WRITE_FILE,
};
use crate::testing::Test;
use crate::value::{EnumDef, StructDef};

#[derive(Debug, Clone, Default)]
pub struct Scope {
    locals: Vec<String>,
    refs: Vec<usize>,
    // The name of each function with its place in the machine. A method that
    // a type takes from a trait is another name of the function there.
    functions: Vec<(String, usize)>,
    // The constants, in their order in the machine.
    constants: Vec<String>,
    structs: Vec<Rc<StructDef>>,
    enums: Vec<Rc<EnumDef>>,
}

pub fn compile(program: &Program, resolved: &Resolved, scope: &Scope) -> Bytecode {
    let mut enums = scope.enums.clone();
    let mut constructors = Vec::new();
    for stmt in &program.stmts {
        let Stmt::Enum(decl) = stmt else {
            continue;
        };
        let def = Rc::new(EnumDef {
            name: decl.name.clone(),
            variants: decl
                .variants
                .iter()
                .map(|v| {
                    (
                        v.name.clone(),
                        v.names.iter().map(|(n, _)| n.clone()).collect(),
                    )
                })
                .collect(),
        });
        for (i, variant) in decl.variants.iter().enumerate() {
            if !variant.fields.is_empty() && variant.names.is_empty() {
                constructors.push(constructor(&def, i, variant.fields.len(), variant.pos));
            }
        }
        enums.push(def);
    }
    let mut decls = program.functions();
    decls.extend(program.defaults());
    let mut names = scope.functions.clone();
    let first = names.iter().map(|(_, place)| place + 1).max().unwrap_or(0);
    let new = decls.iter().map(|(name, _)| name);
    let new = new.chain(constructors.iter().map(|f| &f.name));
    names.extend(new.cloned().zip(first..));
    for (name, of) in &resolved.inherited {
        let (_, place) = names.iter().find(|(n, _)| n == of).expect(RESOLVED);
        names.push((name.clone(), *place));
    }
    let mut structs = scope.structs.clone();
    structs.extend(program.stmts.iter().filter_map(|stmt| match stmt {
        Stmt::Struct(decl) => Some(Rc::new(StructDef {
            name: decl.name.clone(),
            fields: decl.fields.iter().map(|f| f.name.clone()).collect(),
        })),
        _ => None,
    }));
    let decls_of_constants = program.constants();
    let order = (resolved.constants.iter()).map(|&i| decls_of_constants[i]);
    let mut constants = scope.constants.clone();
    constants.extend(order.clone().map(|decl| decl.name.clone()));
    let declared = Declarations {
        functions: &names,
        constants: &constants,
        structs: &structs,
        enums: &enums,
        resolved,
    };
    let mut functions: Vec<_> = decls
        .iter()
        .map(|(name, decl)| function(name, decl, declared))
        .collect();
    functions.extend(constructors);

    let mut compiler = Compiler::new(declared, scope.locals.clone());
    compiler.refs = scope.refs.clone();
    for decl in order {
        compiler.expr(&decl.value);
        compiler.chunk.emit(Op::DefineConstant, decl.pos);
    }
    compiler.stmts(&program.stmts);
    if let Some(expr) = &program.expr {
        compiler.expr(expr);
    }
    let main = Function {
        name: "main".to_string(),
        chunk: compiler.chunk,
    };
    let scope = Scope {
        locals: compiler.locals,
        refs: compiler.refs,
        functions: names,
        constants,
        structs,
        enums,
    };
    Bytecode {
        main: Rc::new(main),
        functions,
        scope,
    }
}

// What has to run before the tests, which is the declarations of the program
// without its other code, and the tests of the file that is run.
pub fn compile_tests(
    mut program: Program,
    resolved: &Resolved,
    scope: &Scope,
) -> (Bytecode, Vec<Test>) {
    let mut found = Vec::new();
    let mut stmts = Vec::new();
    for stmt in program.stmts {
        match stmt {
            Stmt::Test(TestDecl {
                mut function,
                fails,
            }) if function.pos.file == 0 => {
                // No function in a program can have a space in its name.
                let own = format!("test {}", found.len());
                let name = mem::replace(&mut function.name, own);
                found.push((name, function.pos, fails));
                stmts.push(Stmt::Fn(function));
            }
            Stmt::Let { .. } | Stmt::LetPattern { .. } | Stmt::Expr(_) | Stmt::Test(_) => {}
            declaration => stmts.push(declaration),
        }
    }
    program.stmts = stmts;
    program.expr = None;
    let setup = compile(&program, resolved, scope);
    let tests = found
        .into_iter()
        .enumerate()
        .map(|(i, (name, pos, fails))| {
            let callee = Box::new(ExprKind::Var(format!("test {i}")).at(pos));
            let args = Vec::new();
            let call = Program {
                expr: Some(ExprKind::Call { callee, args }.at(pos)),
                ..Program::default()
            };
            Test {
                name,
                pos,
                fails,
                bytecode: compile(&call, &Resolved::default(), &setup.scope),
            }
        });
    let tests = tests.collect();
    (setup, tests)
}

fn function(name: &str, decl: &FnDecl, declared: Declarations) -> Rc<Function> {
    let params = decl.params.iter().map(|p| p.name.clone()).collect();
    let mut compiler = Compiler::new(declared, params);
    compiler.refs = (0..decl.params.len())
        .filter(|&slot| matches!(decl.params[slot].ty, Type::Ref { .. }))
        .collect();
    compiler.returns_ref = matches!(decl.ret, Type::Ref { .. });
    let value = if compiler.returns_ref {
        Compiler::arg
    } else {
        Compiler::expr
    };
    compiler.block_then(&decl.body, decl.pos, value);
    compiler.chunk.emit(Op::Return, decl.pos);
    Rc::new(Function {
        name: name.to_string(),
        chunk: compiler.chunk,
    })
}

// A variant with fields is also a function that makes it, as in
// `let f = Shape::Circle;`.
fn constructor(def: &Rc<EnumDef>, variant: usize, count: usize, pos: Pos) -> Rc<Function> {
    let (name, _) = &def.variants[variant];
    let mut chunk = Chunk::default();
    for slot in 0..count {
        chunk.emit(Op::GetLocal(slot), pos);
    }
    let op = Op::Enum {
        def: Rc::clone(def),
        variant,
        fields: (0..count).collect(),
    };
    chunk.emit(op, pos);
    chunk.emit(Op::Return, pos);
    Rc::new(Function {
        name: qualified_name(&def.name, name),
        chunk,
    })
}

const RESOLVED: &str = "the checker resolves every name";
const NOT_A_PLACE: &str = "a slice or a method result is never assigned to";

// What the whole program declares.
#[derive(Clone, Copy)]
struct Declarations<'a> {
    functions: &'a [(String, usize)],
    constants: &'a [String],
    structs: &'a [Rc<StructDef>],
    enums: &'a [Rc<EnumDef>],
    resolved: &'a Resolved,
}

struct Compiler<'a> {
    declared: Declarations<'a>,
    chunk: Chunk,
    locals: Vec<String>,
    // The slots of the parameters and variables that hold a reference.
    refs: Vec<usize>,
    temps: usize,
    loops: Vec<Loop>,
    // Whether the code is the body of a function that returns a reference.
    returns_ref: bool,
    // Whether the reference that the next call gives is passed on instead
    // of read through. Only that call sees it.
    keep_ref: bool,
}

struct Loop {
    // Where both `continue` and the end of the body jump.
    start: usize,
    temps: usize,
    locals: usize,
    // Whether `break` leaves a value on the stack, as in `loop`.
    gives_value: bool,
    breaks: Vec<usize>,
}

// One way for a value to match a pattern, with an alternative chosen for
// each `|`: the parts of the value to test and the parts to bind to names,
// each with the indexes of the fields that lead to it.
#[derive(Clone, Default)]
struct Way<'p> {
    tests: Vec<(Vec<usize>, &'p Pattern)>,
    binds: Vec<(Vec<usize>, &'p str, Pos)>,
}

// Adds to each of `ways` what `pattern` needs of the part of the value that
// `path` leads to. Each alternative of `|` makes copies of the ways, so `|`
// inside fields multiplies their number.
// `fields` gives the place of each field of a struct pattern.
fn ways<'p>(
    pattern: &'p Pattern,
    path: &[usize],
    mut ways: Vec<Way<'p>>,
    fields: &HashMap<Pos, usize>,
) -> Vec<Way<'p>> {
    match &pattern.kind {
        PatternKind::Wildcard => ways,
        PatternKind::Bind {
            name, subpattern, ..
        } => {
            for way in &mut ways {
                way.binds.push((path.to_vec(), name, pattern.pos));
            }
            match subpattern {
                Some(subpattern) => self::ways(subpattern, path, ways, fields),
                None => ways,
            }
        }
        PatternKind::Or(alternatives) => (alternatives.iter())
            .flat_map(|alternative| self::ways(alternative, path, ways.clone(), fields))
            .collect(),
        PatternKind::Variant { fields: items, .. } => {
            for way in &mut ways {
                way.tests.push((path.to_vec(), pattern));
            }
            for (i, field) in items.iter().enumerate() {
                ways = self::ways(field, &[path, &[i]].concat(), ways, fields);
            }
            ways
        }
        // Any tuple of the type has the items, so only they are tested.
        PatternKind::Tuple(items) => {
            for (i, item) in items.iter().enumerate() {
                ways = self::ways(item, &[path, &[i]].concat(), ways, fields);
            }
            ways
        }
        // Likewise any struct of the type has the fields, but a variant is
        // tested first.
        PatternKind::Struct {
            name,
            fields: patterns,
            ..
        } => {
            if name.contains("::") {
                for way in &mut ways {
                    way.tests.push((path.to_vec(), pattern));
                }
            }
            for (_, pos, field) in patterns {
                let place = *fields.get(pos).expect(RESOLVED);
                ways = self::ways(field, &[path, &[place]].concat(), ways, fields);
            }
            ways
        }
        PatternKind::Int(_)
        | PatternKind::Range(..)
        | PatternKind::Const(_)
        | PatternKind::CharRange(..)
        | PatternKind::ConstRange { .. }
        | PatternKind::Bool(_)
        | PatternKind::Str(_)
        | PatternKind::Char(_) => {
            for way in &mut ways {
                way.tests.push((path.to_vec(), pattern));
            }
            ways
        }
    }
}

impl<'a> Compiler<'a> {
    fn new(declared: Declarations<'a>, locals: Vec<String>) -> Self {
        Self {
            declared,
            chunk: Chunk::default(),
            locals,
            refs: Vec::new(),
            temps: 0,
            loops: Vec::new(),
            returns_ref: false,
            keep_ref: false,
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            match stmt {
                Stmt::Let { name, value, .. } => {
                    // `let r = &a` keeps the reference, as an argument does.
                    // The value that `let r = &f()` borrows stays in a local
                    // as long as `r` does.
                    let is_ref = self.holds_ref(value);
                    self.arg(value);
                    if is_ref {
                        self.refs.push(self.locals.len());
                    }
                    self.chunk.emit(Op::DefineLocal, value.pos);
                    self.locals.push(name.clone());
                }
                // The value goes into a local without a name, as the value
                // of `match` does.
                Stmt::LetPattern {
                    pattern,
                    value,
                    else_branch,
                    ..
                } => {
                    self.expr(value);
                    self.chunk.emit(Op::DefineLocal, value.pos);
                    let slot = self.locals.len();
                    self.locals.push(String::new());
                    let to_else = self.pattern(slot, pattern, else_branch.is_none());
                    let Some(else_branch) = else_branch else {
                        assert!(to_else.is_empty(), "a let pattern matches any value");
                        continue;
                    };
                    let to_end = self.chunk.emit(Op::Jump(0), else_branch.pos);
                    for jump in to_else {
                        self.chunk.patch_jump(jump);
                    }
                    // `else` starts without the variables of the pattern and
                    // never ends, so it leaves nothing to drop.
                    let bound = self.locals.split_off(slot + 1);
                    self.expr(else_branch);
                    self.locals.extend(bound);
                    self.chunk.patch_jump(to_end);
                }
                // A statement drops the `()` of an assignment, so it does
                // not make one.
                Stmt::Expr(
                    expr @ Expr {
                        kind:
                            ExprKind::Assign { .. }
                            | ExprKind::AssignParts { .. }
                            | ExprKind::AssignThrough { .. },
                        ..
                    },
                ) => self.assign(expr),
                Stmt::Expr(expr) => {
                    self.expr(expr);
                    self.chunk.emit(Op::Pop, expr.pos);
                }
                Stmt::Const(_)
                | Stmt::Fn(_)
                | Stmt::Struct(_)
                | Stmt::Enum(_)
                | Stmt::Impl(_)
                | Stmt::Trait(_)
                | Stmt::Test(_) => {}
            }
        }
    }

    fn block(&mut self, block: &Block, pos: Pos) {
        self.block_then(block, pos, Self::expr);
    }

    // A block whose value `value` compiles.
    fn block_then(&mut self, block: &Block, pos: Pos, value: fn(&mut Self, &Expr)) {
        let outer = self.locals.len();
        self.stmts(&block.stmts);
        match &block.expr {
            Some(expr) => value(self, expr),
            None => {
                self.chunk.emit(Op::Unit, pos);
            }
        }
        let count = self.locals.len() - outer;
        if count > 0 {
            self.chunk.emit(Op::DropLocals(count), pos);
            self.locals.truncate(outer);
            self.refs.retain(|&slot| slot < outer);
        }
    }

    fn local(&self, name: &str) -> Option<usize> {
        self.locals.iter().rposition(|n| n == name)
    }

    fn lookup(&self, name: &str) -> Option<Op> {
        if let Some(slot) = self.local(name) {
            return Some(Op::GetLocal(slot));
        }
        if let Some((_, place)) = self.declared.functions.iter().rfind(|(f, _)| f == name) {
            return Some(Op::Function(*place));
        }
        if let Some(place) = self.declared.constants.iter().rposition(|c| c == name) {
            return Some(Op::GetConstant(place));
        }
        // Only a variant without fields is not a function.
        let (def, variant) = self.variant(name)?;
        Some(Op::Enum {
            def: Rc::clone(def),
            variant,
            fields: Vec::new(),
        })
    }

    // The enum of a variant such as `Shape::Circle`, and its place there.
    fn variant(&self, name: &str) -> Option<(&'a Rc<EnumDef>, usize)> {
        let (ty, name) = name.split_once("::")?;
        let def = self.declared.enums.iter().find(|def| def.name == ty)?;
        let variant = def.variants.iter().position(|(v, _)| v == name)?;
        Some((def, variant))
    }

    fn expr(&mut self, expr: &Expr) {
        let pos = expr.pos;
        let keep_ref = mem::take(&mut self.keep_ref);
        match &expr.kind {
            ExprKind::Int(n) => {
                self.chunk.emit(Op::Int(*n), pos);
            }
            ExprKind::Bool(b) => {
                self.chunk.emit(Op::Bool(*b), pos);
            }
            ExprKind::Float(x) => {
                self.chunk.emit(Op::Float(*x), pos);
            }
            ExprKind::Char(c) => {
                self.chunk.emit(Op::Char(*c), pos);
            }
            ExprKind::Str(s) => {
                self.chunk.emit(Op::Str(Rc::new(s.clone())), pos);
            }
            ExprKind::Var(name) => {
                let op = self.lookup(name).expect(RESOLVED);
                let is_ref = matches!(op, Op::GetLocal(slot) if self.refs.contains(&slot));
                self.chunk.emit(op, pos);
                if is_ref {
                    self.chunk.emit(Op::Load, pos);
                }
            }
            ExprKind::Call { callee, args } => {
                // Only the built-in functions pass the checker without a
                // declaration.
                if let ExprKind::Var(name) = &callee.kind
                    && self.lookup(name).is_none()
                {
                    return self.builtin(name, args, pos);
                }
                // A reference to the `fn mut` lets the call keep the copies
                // it changes.
                if self.declared.resolved.changing_calls.contains(&pos) {
                    self.borrow(callee, pos);
                } else {
                    self.expr(callee);
                }
                self.temps += 1;
                let outer = self.locals.len();
                for arg in args {
                    self.arg(arg);
                    self.temps += 1;
                }
                self.temps -= args.len() + 1;
                self.chunk.emit(Op::Call(args.len()), pos);
                self.drop_temporaries(outer, pos);
                if self.declared.resolved.ref_calls.contains(&pos) && !keep_ref {
                    self.chunk.emit(Op::Load, pos);
                }
            }
            // Outside of an argument, as in `(&mut a).x`, a reference is only
            // read through, so `&f()` is the value of `f()`.
            ExprKind::Ref { target, .. } if self.declared.resolved.temporaries.contains(&pos) => {
                self.expr(target);
            }
            ExprKind::Ref { target, .. } => {
                self.borrow(target, pos);
                self.chunk.emit(Op::Load, pos);
            }
            // A reference is read through wherever it is not an argument, so
            // `*r` is the same as `r`.
            ExprKind::Deref(operand) => self.expr(operand),
            ExprKind::Unary { op, operand } => {
                self.expr(operand);
                self.chunk.emit(Op::Unary(op.clone()), pos);
            }
            ExprKind::Binary { left, rest } => self.binary(left, rest),
            ExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                self.expr(start);
                self.temps += 1;
                self.expr(end);
                self.temps -= 1;
                self.chunk.emit(Op::Range(*inclusive), expr.pos);
            }
            ExprKind::Logical { left, rest } => {
                self.expr(left);
                for (op, pos, right) in rest {
                    self.logical(op, right, *pos);
                }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) | ExprKind::Interp(items) => {
                for item in items {
                    self.expr(item);
                    self.temps += 1;
                }
                self.temps -= items.len();
                let op = match &expr.kind {
                    ExprKind::Array(_) => Op::Array(items.len()),
                    ExprKind::Tuple(_) => Op::Tuple(items.len()),
                    _ => Op::Format(items.len()),
                };
                self.chunk.emit(op, pos);
            }
            ExprKind::Formatted { value, format } => {
                self.expr(value);
                self.chunk.emit(Op::Write(*format), pos);
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    self.expr(key);
                    self.temps += 1;
                    self.expr(value);
                    self.temps += 1;
                }
                self.temps -= 2 * entries.len();
                self.chunk.emit(Op::Map(entries.len()), pos);
            }
            ExprKind::Struct { name, fields, base } => {
                let variant = self.variant(name);
                let def = self.declared.structs.iter().find(|def| &def.name == name);
                let names = match variant {
                    Some((def, variant)) => &def.variants[variant].1,
                    None => &def.expect(RESOLVED).fields,
                };
                let mut places = Vec::new();
                for (field, field_pos, value) in fields {
                    if self.declared.resolved.ref_fields.contains_key(field_pos) {
                        self.arg(value);
                    } else {
                        self.expr(value);
                    }
                    self.temps += 1;
                    let place = names.iter().position(|f| f == field);
                    places.push(place.expect(RESOLVED));
                }
                self.temps -= fields.len();
                let op = match (base, variant) {
                    (Some(base), _) => {
                        self.temps += fields.len();
                        self.expr(base);
                        self.temps -= fields.len();
                        Op::StructUpdate(places)
                    }
                    (None, Some((def, variant))) => Op::Enum {
                        def: Rc::clone(def),
                        variant,
                        fields: places,
                    },
                    (None, None) => Op::Struct {
                        def: Rc::clone(def.expect(RESOLVED)),
                        fields: places,
                    },
                };
                self.chunk.emit(op, pos);
            }
            ExprKind::Access { target, path } => self.access(target, path, keep_ref),
            ExprKind::Match { scrutinee, arms } => self.match_expr(scrutinee, arms, pos),
            ExprKind::Assign { .. }
            | ExprKind::AssignParts { .. }
            | ExprKind::AssignThrough { .. } => {
                self.assign(expr);
                self.chunk.emit(Op::Unit, pos);
            }
            ExprKind::Block(block) => self.block(block, pos),
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.expr(cond);
                let to_else = self.chunk.emit(Op::JumpIfFalse(0), cond.pos);
                self.block(then_branch, pos);
                let to_end = self.chunk.emit(Op::Jump(0), pos);
                self.chunk.patch_jump(to_else);
                self.else_branch(else_branch.as_deref(), pos);
                self.chunk.patch_jump(to_end);
            }
            ExprKind::IfLet {
                conditions,
                then_branch,
                else_branch,
            } => self.if_let(conditions, then_branch, else_branch.as_deref(), pos),
            ExprKind::While { cond, body } => {
                let start = self.chunk.code.len();
                self.expr(cond);
                let to_exit = self.chunk.emit(Op::JumpIfFalse(0), cond.pos);
                self.loops.push(Loop {
                    start,
                    temps: self.temps,
                    locals: self.locals.len(),
                    gives_value: false,
                    breaks: Vec::new(),
                });
                self.block(body, pos);
                self.chunk.emit(Op::Pop, pos);
                self.chunk.emit(Op::Jump(start), pos);
                let innermost = self.loops.pop().expect("pushed above");
                self.chunk.patch_jump(to_exit);
                for jump in innermost.breaks {
                    self.chunk.patch_jump(jump);
                }
                self.chunk.emit(Op::Unit, pos);
            }
            ExprKind::WhileLet { conditions, body } => self.while_let(conditions, body, pos),
            ExprKind::Loop(body) => {
                let start = self.chunk.code.len();
                self.loops.push(Loop {
                    start,
                    temps: self.temps,
                    locals: self.locals.len(),
                    gives_value: true,
                    breaks: Vec::new(),
                });
                self.block(body, pos);
                self.chunk.emit(Op::Pop, pos);
                self.chunk.emit(Op::Jump(start), pos);
                let innermost = self.loops.pop().expect("pushed above");
                for jump in innermost.breaks {
                    self.chunk.patch_jump(jump);
                }
            }
            ExprKind::For {
                var, iter, body, ..
            } => self.for_loop(var, iter, body, pos),
            ExprKind::Break(value) => {
                let gives_value = self.innermost_loop().gives_value;
                if let Some(value) = value {
                    self.expr(value);
                } else if gives_value {
                    self.chunk.emit(Op::Unit, pos);
                }
                self.leave_loop_body(gives_value, pos);
                let jump = self.chunk.emit(Op::Jump(0), pos);
                self.innermost_loop().breaks.push(jump);
            }
            ExprKind::Continue => {
                self.leave_loop_body(false, pos);
                let start = self.innermost_loop().start;
                self.chunk.emit(Op::Jump(start), pos);
            }
            ExprKind::Closure { params, body, .. } => self.closure(params, body, pos),
            ExprKind::Try(operand) => {
                self.expr(operand);
                let ok = *self.declared.resolved.tries.get(&pos).expect(RESOLVED);
                let to_value = self.chunk.emit(Op::Try { ok, target: 0 }, pos);
                self.chunk.emit(Op::Return, pos);
                self.chunk.patch_jump(to_value);
            }
            ExprKind::Return(value) => {
                match value {
                    Some(value) if self.returns_ref => self.arg(value),
                    Some(value) => self.expr(value),
                    None => {
                        self.chunk.emit(Op::Unit, pos);
                    }
                }
                self.chunk.emit(Op::Return, pos);
            }
        }
    }

    fn else_branch(&mut self, else_branch: Option<&Expr>, pos: Pos) {
        match else_branch {
            Some(else_branch) => self.expr(else_branch),
            None => {
                self.chunk.emit(Op::Unit, pos);
            }
        }
    }

    // Tests `conditions` in turn. The value of each `let` goes into a local
    // without a name, as in `match`, followed by the names of its pattern.
    // Gives the jumps of each condition that fails, with the number of locals
    // there, to pass to `failed`.
    fn conditions(&mut self, conditions: &[Condition]) -> Vec<(usize, Vec<usize>)> {
        let tests = conditions.iter().map(|condition| match condition {
            Condition::Expr(cond) => {
                self.expr(cond);
                let jump = self.chunk.emit(Op::JumpIfFalse(0), cond.pos);
                (self.locals.len(), vec![jump])
            }
            Condition::Let(pattern, value) => {
                self.expr(value);
                self.chunk.emit(Op::DefineLocal, value.pos);
                let slot = self.locals.len();
                self.locals.push(String::new());
                (slot + 1, self.pattern(slot, pattern, false))
            }
        });
        tests.collect()
    }

    // Goes where a condition fails and leaves only the first `outer` locals.
    // The later a condition is, the more locals there are to drop, so each
    // drops its own and runs into the code of the one before it.
    fn failed(&mut self, tests: Vec<(usize, Vec<usize>)>, outer: usize, pos: Pos) {
        let mut left: Vec<usize> = tests.iter().map(|(locals, _)| *locals).collect();
        left.insert(0, outer);
        for ((locals, jumps), left) in tests.into_iter().zip(left).rev() {
            for jump in jumps {
                self.chunk.patch_jump(jump);
            }
            if locals > left {
                self.chunk.emit(Op::DropLocals(locals - left), pos);
            }
        }
    }

    fn if_let(
        &mut self,
        conditions: &[Condition],
        then_branch: &Block,
        else_branch: Option<&Expr>,
        pos: Pos,
    ) {
        let outer = self.locals.len();
        let tests = self.conditions(conditions);
        self.block(then_branch, pos);
        self.chunk
            .emit(Op::DropLocals(self.locals.len() - outer), pos);
        self.locals.truncate(outer);
        let to_end = self.chunk.emit(Op::Jump(0), pos);
        self.failed(tests, outer, pos);
        self.else_branch(else_branch, pos);
        self.chunk.patch_jump(to_end);
    }

    // `break` and `continue` drop the values and the names of the patterns,
    // as the loop starts below them.
    fn while_let(&mut self, conditions: &[Condition], body: &Block, pos: Pos) {
        let start = self.chunk.code.len();
        let outer = self.locals.len();
        let tests = self.conditions(conditions);
        self.loops.push(Loop {
            start,
            temps: self.temps,
            locals: outer,
            gives_value: false,
            breaks: Vec::new(),
        });
        self.block(body, pos);
        self.chunk.emit(Op::Pop, pos);
        self.chunk
            .emit(Op::DropLocals(self.locals.len() - outer), pos);
        self.chunk.emit(Op::Jump(start), pos);
        let innermost = self.loops.pop().expect("pushed above");
        self.locals.truncate(outer);
        self.failed(tests, outer, pos);
        for jump in innermost.breaks {
            self.chunk.patch_jump(jump);
        }
        self.chunk.emit(Op::Unit, pos);
    }

    // Keeps the value in a local without a name, then tries the arms in
    // order. The checker makes sure that one of them matches.
    fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], pos: Pos) {
        self.expr(scrutinee);
        self.chunk.emit(Op::DefineLocal, scrutinee.pos);
        let slot = self.locals.len();
        self.locals.push(String::new());
        let mut to_end = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            let outer = self.locals.len();
            let to_next = self.pattern(slot, &arm.pattern, false);
            let count = self.locals.len() - outer;
            let to_guard_failed = arm.guard.as_ref().map(|guard| {
                self.expr(guard);
                self.chunk.emit(Op::JumpIfFalse(0), guard.pos)
            });
            self.expr(&arm.body);
            if count > 0 {
                self.chunk.emit(Op::DropLocals(count), pos);
            }
            if i + 1 < arms.len() || to_guard_failed.is_some() {
                to_end.push(self.chunk.emit(Op::Jump(0), pos));
            }
            if let Some(to_guard_failed) = to_guard_failed {
                self.chunk.patch_jump(to_guard_failed);
                if count > 0 {
                    self.chunk.emit(Op::DropLocals(count), pos);
                }
            }
            self.locals.truncate(outer);
            for jump in to_next {
                self.chunk.patch_jump(jump);
            }
        }
        for jump in to_end {
            self.chunk.patch_jump(jump);
        }
        self.chunk.emit(Op::DropLocals(1), pos);
        self.locals.pop();
    }

    // The captured variables go first among the locals of the closure,
    // followed by its parameters.
    fn closure(&mut self, params: &[Param], body: &Expr, pos: Pos) {
        let captures = &self.declared.resolved.closures[&pos];
        for name in captures {
            let op = self.lookup(name).expect(RESOLVED);
            self.chunk.emit(op, pos);
        }
        let mut locals = captures.clone();
        locals.extend(params.iter().map(|p| p.name.clone()));
        let mut compiler = Compiler::new(self.declared, locals);
        compiler.refs = (0..params.len())
            .filter(|&i| (self.declared.resolved.ref_params).contains(&params[i].pos))
            .map(|i| captures.len() + i)
            .collect();
        compiler.expr(body);
        compiler.chunk.emit(Op::Return, pos);
        let function = Rc::new(Function {
            name: "closure".to_string(),
            chunk: compiler.chunk,
        });
        let captures = captures.len();
        self.chunk.emit(Op::Closure { function, captures }, pos);
    }

    // Tries the ways to match `pattern` in turn on the value in `slot` and
    // binds the names of the first one that fits. Gives the jumps to patch
    // to where the next arm starts. A pattern that matches every value, as
    // `total` tells, needs no tests in its last way, which is all that is
    // left when the others fail.
    fn pattern(&mut self, slot: usize, pattern: &Pattern, total: bool) -> Vec<usize> {
        let ways = ways(
            pattern,
            &[],
            vec![Way::default()],
            &self.declared.resolved.fields,
        );
        // Every way binds the same names, and binds them in this order, so
        // the variables take the same slots whichever way fits.
        let mut names: Vec<&str> = Vec::new();
        for (_, name, _) in &ways[0].binds {
            if !names.contains(name) {
                names.push(name);
            }
        }
        let mut to_bound = Vec::new();
        let mut to_next = Vec::new();
        for (i, way) in ways.iter().enumerate() {
            for jump in to_next.drain(..) {
                self.chunk.patch_jump(jump);
            }
            let tests = if total && i + 1 == ways.len() {
                &[][..]
            } else {
                &way.tests[..]
            };
            for (path, test) in tests {
                let checks = match &test.kind {
                    PatternKind::Variant { name, .. } | PatternKind::Struct { name, .. } => {
                        let (_, variant) = self.variant(name).expect(RESOLVED);
                        vec![vec![Op::IsVariant(variant)]]
                    }
                    PatternKind::Int(n) => vec![vec![Op::Int(*n), Op::Binary(BinaryOp::Eq)]],
                    PatternKind::Range(least, greatest) => {
                        let mut checks = Vec::new();
                        if *least > i64::MIN {
                            checks.push(vec![Op::Int(*least), Op::Binary(BinaryOp::Ge)]);
                        }
                        if *greatest < i64::MAX {
                            checks.push(vec![Op::Int(*greatest), Op::Binary(BinaryOp::Le)]);
                        }
                        checks
                    }
                    PatternKind::CharRange(first, last) => {
                        let mut checks = Vec::new();
                        if *first > '\0' {
                            checks.push(vec![Op::Char(*first), Op::Binary(BinaryOp::Ge)]);
                        }
                        if *last < char::MAX {
                            checks.push(vec![Op::Char(*last), Op::Binary(BinaryOp::Le)]);
                        }
                        checks
                    }
                    PatternKind::Const(value) => {
                        vec![vec![self.pattern_value(value), Op::Binary(BinaryOp::Eq)]]
                    }
                    PatternKind::ConstRange {
                        start,
                        end,
                        inclusive,
                    } => {
                        let last = if *inclusive {
                            BinaryOp::Le
                        } else {
                            BinaryOp::Lt
                        };
                        let ends = [(start, BinaryOp::Ge), (end, last)];
                        let checks = ends.into_iter().filter_map(|(end, op)| {
                            let value = self.pattern_value(end.as_ref()?);
                            Some(vec![value, Op::Binary(op)])
                        });
                        checks.collect()
                    }
                    PatternKind::Bool(b) => vec![vec![Op::Bool(*b), Op::Binary(BinaryOp::Eq)]],
                    PatternKind::Str(s) => {
                        let s = Op::Str(Rc::new(s.clone()));
                        vec![vec![s, Op::Binary(BinaryOp::Eq)]]
                    }
                    PatternKind::Char(c) => vec![vec![Op::Char(*c), Op::Binary(BinaryOp::Eq)]],
                    _ => unreachable!("only variants and literals are tested"),
                };
                for ops in checks {
                    self.load(slot, path, test.pos);
                    for op in ops {
                        self.chunk.emit(op, test.pos);
                    }
                    to_next.push(self.chunk.emit(Op::JumpIfFalse(0), test.pos));
                }
            }
            for name in &names {
                // Of two variables with the same name, only the later one
                // can be used.
                let (path, _, pos) = (way.binds.iter())
                    .rfind(|(_, n, _)| n == name)
                    .expect("the checker makes every alternative bind the same names");
                self.load(slot, path, *pos);
                self.chunk.emit(Op::DefineLocal, *pos);
            }
            if i + 1 < ways.len() {
                to_bound.push(self.chunk.emit(Op::Jump(0), pattern.pos));
            }
        }
        for jump in to_bound {
            self.chunk.patch_jump(jump);
        }
        self.locals.extend(names.into_iter().map(String::from));
        to_next
    }

    // An int, a character or a constant in a pattern.
    fn pattern_value(&self, value: &Expr) -> Op {
        match &value.kind {
            ExprKind::Int(n) => Op::Int(*n),
            ExprKind::Char(c) => Op::Char(*c),
            ExprKind::Var(name) => self.lookup(name).expect(RESOLVED),
            _ => unreachable!("a pattern has only ints, characters and constants"),
        }
    }

    // Puts the part of the value in `slot` that `path` leads to on the stack.
    fn load(&mut self, slot: usize, path: &[usize], pos: Pos) {
        self.chunk.emit(Op::GetLocal(slot), pos);
        for &field in path {
            self.chunk.emit(Op::Field(field), pos);
        }
    }

    // The int that a range gives next and its last one go into locals, or an
    // array and the count of the items it gave. A string runs as the array of
    // its characters, and a map as that of its entries. These locals have no
    // name, so no program can reach them.
    fn for_loop(&mut self, var: &str, iter: &Expr, body: &Block, pos: Pos) {
        let outer = self.locals.len();
        self.expr(iter);
        let mut step = Op::NextItem {
            items: outer,
            target: 0,
        };
        match self.declared.resolved.loops.get(&iter.pos).expect(RESOLVED) {
            Iteration::Range => {
                self.chunk.emit(Op::Bounds, iter.pos);
                self.define_hidden(iter.pos);
                step = Op::NextInt {
                    counter: outer,
                    target: 0,
                };
            }
            Iteration::Array => {}
            Iteration::Str => {
                self.chunk.emit(Op::Chars, iter.pos);
            }
            Iteration::Map => {
                self.chunk.emit(Op::Entries, iter.pos);
            }
        }
        self.define_hidden(iter.pos);
        if let Op::NextItem { .. } = step {
            self.chunk.emit(Op::Int(0), pos);
            self.define_hidden(pos);
        }
        let next = self.chunk.emit(step, pos);
        self.loops.push(Loop {
            start: next,
            temps: self.temps,
            locals: self.locals.len(),
            gives_value: false,
            breaks: Vec::new(),
        });
        self.locals.push(var.to_string());
        self.block(body, pos);
        self.chunk.emit(Op::Pop, pos);
        self.chunk.emit(Op::DropLocals(1), pos);
        self.locals.pop();
        self.chunk.emit(Op::Jump(next), pos);
        let innermost = self.loops.pop().expect("pushed above");
        self.chunk.patch_jump(next);
        for jump in innermost.breaks {
            self.chunk.patch_jump(jump);
        }
        self.chunk.emit(Op::DropLocals(2), pos);
        self.locals.truncate(outer);
        self.chunk.emit(Op::Unit, pos);
    }

    fn define_hidden(&mut self, pos: Pos) {
        self.chunk.emit(Op::DefineLocal, pos);
        self.locals.push(String::new());
    }

    // Whether `value` gives a reference: `&a`, a variable that holds one,
    // which is passed on, a call that returns one, or a field that holds one.
    fn holds_ref(&self, value: &Expr) -> bool {
        match &value.kind {
            ExprKind::Ref { .. } => true,
            ExprKind::Var(name) => self
                .local(name)
                .is_some_and(|slot| self.refs.contains(&slot)),
            _ => self.ref_call(value),
        }
    }

    // Whether `value` gives a reference that is in no variable: one that a
    // call returns, or one in a field, as in `w.r`.
    fn ref_call(&self, value: &Expr) -> bool {
        match &value.kind {
            ExprKind::Call { .. } => self.declared.resolved.ref_calls.contains(&value.pos),
            ExprKind::Access { path, .. } => match path.last() {
                Some((pos, Access::Method { .. })) => {
                    self.declared.resolved.ref_calls.contains(pos)
                }
                Some((pos, Access::Field(_))) => {
                    self.declared.resolved.ref_fields.contains_key(pos)
                }
                _ => false,
            },
            _ => false,
        }
    }

    // A reference is passed on, not read through.
    fn arg(&mut self, arg: &Expr) {
        match &arg.kind {
            ExprKind::Ref { target, .. } => self.borrow(target, arg.pos),
            ExprKind::Var(name)
                if let Some(slot) = self.local(name)
                    && self.refs.contains(&slot) =>
            {
                self.chunk.emit(Op::GetLocal(slot), arg.pos);
            }
            _ => {
                self.keep_ref = self.ref_call(arg);
                self.expr(arg);
            }
        }
    }

    fn borrow(&mut self, target: &Expr, pos: Pos) {
        if self.declared.resolved.temporaries.contains(&pos) {
            self.expr(target);
            self.borrow_temporary(pos);
            return;
        }
        // `&mut *w.r` borrows what the reference in `w.r` leads to, which
        // `Op::Ref` follows to.
        let target = match &target.kind {
            ExprKind::Deref(operand) if matches!(operand.kind, ExprKind::Access { .. }) => {
                &**operand
            }
            _ => target,
        };
        let (var, path) = match &target.kind {
            ExprKind::Access { target, path } => (&**target, &path[..]),
            _ => (target, &[][..]),
        };
        self.borrow_place(var, path, pos);
    }

    // A reference in the variable `var` leads `Op::Ref` to its own place, so
    // `r.inc()` passes on the reference in `r`.
    fn borrow_place(&mut self, var: &Expr, path: &[(Pos, Access)], pos: Pos) {
        // `&mut *r` borrows what `r` leads to, as `&mut r` does.
        let var = match &var.kind {
            ExprKind::Deref(operand) => &**operand,
            _ => var,
        };
        let ExprKind::Var(name) = &var.kind else {
            panic!("the checker only lets a variable be borrowed");
        };
        let path = self.place_path(path);
        self.temps -= indexes(&path);
        let slot = self.local(name).expect(RESOLVED);
        self.chunk.emit(Op::Ref { slot, path }, pos);
    }

    // A reference to the value on the stack, which goes into a local
    // without a name for as long as the reference is used.
    fn borrow_temporary(&mut self, pos: Pos) {
        self.define_hidden(pos);
        let slot = self.locals.len() - 1;
        let path = Vec::new();
        self.chunk.emit(Op::Ref { slot, path }, pos);
    }

    // Drops the values that the references among the arguments of a call
    // led to, which `outer` locals preceded.
    fn drop_temporaries(&mut self, outer: usize, pos: Pos) {
        let count = self.locals.len() - outer;
        if count > 0 {
            self.chunk.emit(Op::DropLocals(count), pos);
            self.locals.truncate(outer);
        }
    }

    fn binary(&mut self, left: &Expr, rest: &[(BinaryOp, Pos, Expr)]) {
        self.expr(left);
        for (op, pos, right) in rest {
            self.temps += 1;
            self.expr(right);
            self.temps -= 1;
            self.chunk.emit(Op::Binary(op.clone()), *pos);
        }
    }

    // Leaves both sides of a comparison on the stack and gives its operation,
    // so that the error can show them, or leaves the bool of another condition.
    fn assertion(&mut self, condition: &Expr) -> Option<BinaryOp> {
        if let ExprKind::Binary { left, rest } = &condition.kind
            && let Some(((op, _, right), rest)) = rest.split_last()
            && op.comparison().is_some()
        {
            self.binary(left, rest);
            self.temps += 1;
            self.expr(right);
            self.temps -= 1;
            return Some(op.clone());
        }
        self.expr(condition);
        None
    }

    fn builtin(&mut self, name: &str, args: &[Expr], pos: Pos) {
        match (name, args) {
            (PRINT, [value]) => {
                self.expr(value);
                self.chunk.emit(Op::Print, pos);
            }
            (EPRINT, [value]) => {
                self.expr(value);
                self.chunk.emit(Op::Eprint, pos);
            }
            (READ_LINE, []) => {
                self.chunk.emit(Op::ReadLine(self.option()), pos);
            }
            (ARGS, []) => {
                self.chunk.emit(Op::Args, pos);
            }
            (RANDOM_SEED, []) => {
                self.chunk.emit(Op::RandomSeed, pos);
            }
            (NOW, []) => {
                self.chunk.emit(Op::Now, pos);
            }
            (CLOCK, []) => {
                self.chunk.emit(Op::Clock, pos);
            }
            (SLEEP, [seconds]) => {
                self.expr(seconds);
                self.chunk.emit(Op::Sleep, pos);
            }
            (PANIC, [message]) => {
                self.expr(message);
                self.chunk.emit(Op::Panic, pos);
            }
            (EXIT, [code]) => {
                self.expr(code);
                self.chunk.emit(Op::Exit, pos);
            }
            (ASSERT, [condition]) => {
                let op = self.assertion(condition);
                self.chunk.emit(Op::Assert(op), pos);
            }
            (READ_FILE, [path]) => {
                self.expr(path);
                self.chunk
                    .emit(Op::ReadFile(self.builtin_enum(RESULT)), pos);
            }
            (LIST_DIR, [path]) => {
                self.expr(path);
                self.chunk.emit(Op::ListDir(self.builtin_enum(RESULT)), pos);
            }
            (MAKE_DIR | REMOVE_FILE | REMOVE_DIR, [path]) => {
                self.expr(path);
                let result = self.builtin_enum(RESULT);
                let op = match name {
                    MAKE_DIR => Op::MakeDir(result),
                    REMOVE_FILE => Op::RemoveFile(result),
                    _ => Op::RemoveDir(result),
                };
                self.chunk.emit(op, pos);
            }
            (IS_DIR, [path]) => {
                self.expr(path);
                self.chunk.emit(Op::IsDir, pos);
            }
            (EXISTS, [path]) => {
                self.expr(path);
                self.chunk.emit(Op::Exists, pos);
            }
            (WRITE_FILE | APPEND_FILE | RENAME, [path, second]) => {
                self.expr(path);
                self.temps += 1;
                self.expr(second);
                self.temps -= 1;
                let result = self.builtin_enum(RESULT);
                let op = match name {
                    WRITE_FILE => Op::WriteFile(result),
                    APPEND_FILE => Op::AppendFile(result),
                    _ => Op::Rename(result),
                };
                self.chunk.emit(op, pos);
            }
            _ => panic!("the checker only lets built-in functions be called with their arguments"),
        }
    }

    // A method takes the value before it as its first argument, which must
    // follow the function on the stack, so the path is compiled from its
    // last method backwards.
    fn access(&mut self, target: &Expr, path: &[(Pos, Access)], keep_ref: bool) {
        let slot = match &target.kind {
            ExprKind::Var(name) => self.local(name),
            _ => None,
        };
        let last = path
            .iter()
            .rposition(|(_, step)| matches!(step, Access::Method { .. }));
        let rest = match last {
            Some(i) => {
                let (pos, Access::Method { args, .. }) = &path[i] else {
                    unreachable!("rposition finds a method");
                };
                self.method(target, &path[..i], args, *pos);
                let rest = &path[i + 1..];
                if self.declared.resolved.ref_calls.contains(pos) && !(keep_ref && rest.is_empty())
                {
                    self.chunk.emit(Op::Load, *pos);
                }
                rest
            }
            None => {
                let read = slot.map_or(0, |slot| self.read_steps(slot, path, target.pos));
                match read.checked_sub(1) {
                    Some(last) => self.load_field(path[last].0, keep_ref && read == path.len()),
                    None => self.expr(target),
                }
                &path[read..]
            }
        };
        for (i, (pos, step)) in rest.iter().enumerate() {
            self.temps += 1;
            let op = match step {
                Access::Index(index) => {
                    self.expr(index);
                    if self.declared.resolved.slices.contains(pos) {
                        Op::SliceBy
                    } else {
                        Op::Index
                    }
                }
                Access::Slice { start, end } => {
                    let bounds: Vec<&Expr> = step.exprs().collect();
                    for bound in &bounds {
                        self.expr(bound);
                        self.temps += 1;
                    }
                    self.temps -= bounds.len();
                    Op::Slice {
                        start: start.is_some(),
                        end: end.is_some(),
                    }
                }
                Access::Field(_) => Op::Field(self.field(*pos)),
                Access::Method { .. } => unreachable!("the last method is called above"),
            };
            self.temps -= 1;
            self.chunk.emit(op, *pos);
            self.load_field(*pos, keep_ref && i + 1 == rest.len());
        }
    }

    // Reads what the first steps of `path` lead to from the variable at `pos`
    // with one op, without the values on the way on the stack, and gives the
    // number of these steps: a field, or an index with the fields around it. An
    // index that could change the variable is left out, as it comes second.
    fn read_steps(&mut self, slot: usize, path: &[(Pos, Access)], pos: Pos) -> usize {
        let resolved = &self.declared.resolved;
        let fields = |path: &[(Pos, Access)]| {
            let mut fields = Vec::new();
            for (pos, step) in path {
                // What follows is behind the reference in this field.
                let through = (fields.last()).is_some_and(|(_, is_ref)| *is_ref);
                if through || !matches!(step, Access::Field(_)) {
                    break;
                }
                fields.push((self.field(*pos), resolved.ref_fields.contains_key(pos)));
            }
            fields
        };
        let before = fields(path);
        let behind = before.last().is_some_and(|(_, is_ref)| *is_ref);
        if let Some((pos, Access::Index(index))) = path.get(before.len())
            && !behind
            && !resolved.slices.contains(pos)
            && self.only_reads(index)
        {
            let after = fields(&path[before.len() + 1..]);
            let read = before.len() + 1 + after.len();
            let op = Op::GetItem {
                slot,
                before: before.len(),
                fields: before
                    .iter()
                    .chain(&after)
                    .map(|(field, _)| *field)
                    .collect(),
            };
            self.expr(index);
            self.chunk.emit(op, *pos);
            return read;
        }
        let Some(&(field, _)) = before.first() else {
            return 0;
        };
        self.chunk.emit(Op::GetField { slot, field }, pos);
        1
    }

    // Whether `expr` has nothing that could change a variable, such as a call.
    fn only_reads(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Int(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Bool(_) => true,
            ExprKind::Var(_) => true,
            ExprKind::Unary { operand, .. } | ExprKind::Deref(operand) => self.only_reads(operand),
            ExprKind::Binary { left, rest } => {
                self.only_reads(left) && rest.iter().all(|(_, _, right)| self.only_reads(right))
            }
            ExprKind::Tuple(items) => items.iter().all(|item| self.only_reads(item)),
            ExprKind::Access { target, path } => {
                self.only_reads(target)
                    && path.iter().all(|(pos, step)| match step {
                        Access::Field(_) => true,
                        Access::Index(index) => self.only_reads(index),
                        Access::Slice { .. } => false,
                        Access::Method { .. } => {
                            matches!(self.declared.resolved.methods.get(pos), Some(Method::Len))
                        }
                    })
            }
            _ => false,
        }
    }

    // Reads through the reference that the field at `pos` holds, if it holds one.
    fn load_field(&mut self, pos: Pos, keep_ref: bool) {
        if self.declared.resolved.ref_fields.contains_key(&pos) && !keep_ref {
            self.chunk.emit(Op::Load, pos);
        }
    }

    // Whether the value a method is called on is behind a reference that a
    // call returns, as in `f(&mut a).push(1)`, or one in a field, as in
    // `w.r.push(1)`.
    fn returned_receiver(&self, target: &Expr, path: &[(Pos, Access)]) -> bool {
        match path.last() {
            None => self.ref_call(target),
            Some((pos, Access::Method { .. })) => self.declared.resolved.ref_calls.contains(pos),
            Some((pos, Access::Field(_))) => self.declared.resolved.ref_fields.contains_key(pos),
            Some(_) => false,
        }
    }

    fn receiver_ref(&mut self, target: &Expr, path: &[(Pos, Access)]) {
        if path.is_empty() {
            self.arg(target);
        } else {
            self.access(target, path, true);
        }
    }

    // The local and the path to the place that `push` and the like change,
    // with the indexes on the stack. A reference that a call returns goes
    // into a local without a name, which leads to its place.
    fn changed_place(
        &mut self,
        target: &Expr,
        path: &[(Pos, Access)],
        pos: Pos,
    ) -> (usize, Vec<Step>) {
        if self.returned_receiver(target, path) {
            self.receiver_ref(target, path);
            self.define_hidden(pos);
            return (self.locals.len() - 1, Vec::new());
        }
        let ExprKind::Var(name) = &target.kind else {
            panic!("the checker only lets a method change a variable or a returned reference");
        };
        let path = self.place_path(path);
        (self.local(name).expect(RESOLVED), path)
    }

    // `target` and `path` lead to the value the method is called on.
    fn method(&mut self, target: &Expr, path: &[(Pos, Access)], args: &[Expr], pos: Pos) {
        let resolved = self.declared.resolved;
        let outer = self.locals.len();
        let op = match resolved.methods.get(&pos).expect(RESOLVED) {
            method @ (Method::User { .. } | Method::Trait { .. }) => {
                let (callee, borrow) = match method {
                    Method::User { name, borrow } => (self.lookup(name).expect(RESOLVED), *borrow),
                    // `FindMethod` puts the function here.
                    Method::Trait { borrow, .. } => (Op::Unit, borrow.is_some()),
                    _ => unreachable!(),
                };
                self.chunk.emit(callee, pos);
                self.temps += 1;
                if borrow && resolved.temporaries.contains(&pos) {
                    self.access(target, path, false);
                    self.borrow_temporary(pos);
                } else if borrow && self.returned_receiver(target, path) {
                    self.receiver_ref(target, path);
                } else if borrow {
                    self.borrow_place(target, path, pos);
                } else {
                    self.access(target, path, false);
                }
                self.temps += 1;
                for arg in args {
                    self.arg(arg);
                    self.temps += 1;
                }
                self.temps -= args.len() + 2;
                let argc = args.len() + 1;
                if let Method::Trait { of, name, .. } = method {
                    let (of, name) = (Rc::from(of.as_str()), Rc::from(name.as_str()));
                    self.chunk.emit(Op::FindMethod { of, name, argc }, pos);
                }
                Op::Call(argc)
            }
            Method::Push => {
                let [value] = args else {
                    panic!("the checker gives push one argument");
                };
                let (slot, path) = self.changed_place(target, path, pos);
                self.expr(value);
                self.temps -= indexes(&path);
                Op::Push { slot, path }
            }
            method @ (Method::Insert | Method::Remove) => {
                let (slot, path) = self.changed_place(target, path, pos);
                for arg in args {
                    self.expr(arg);
                    self.temps += 1;
                }
                self.temps -= args.len() + indexes(&path);
                let option = self.option();
                match method {
                    Method::Insert => Op::Insert { slot, path, option },
                    _ => Op::Remove { slot, path, option },
                }
            }
            method @ (Method::Pop | Method::Sort | Method::Reverse) => {
                let (slot, path) = self.changed_place(target, path, pos);
                self.temps -= indexes(&path);
                match method {
                    Method::Pop => Op::ArrayPop {
                        slot,
                        path,
                        option: self.option(),
                    },
                    Method::Sort => Op::Sort { slot, path },
                    _ => Op::Reverse { slot, path },
                }
            }
            // The other methods only read the value.
            method => {
                self.access(target, path, false);
                match method {
                    Method::Len => Op::Len,
                    Method::Bytes => Op::Bytes,
                    Method::Chars => Op::Chars,
                    Method::IsDigit => Op::IsDigit,
                    Method::IsAlpha => Op::IsAlpha,
                    Method::IsSpace => Op::IsSpace,
                    Method::ToInt => Op::ToInt,
                    Method::ToChar => Op::ToChar(self.option()),
                    Method::ToStr => Op::ToStr,
                    Method::ParseInt if args.is_empty() => Op::ParseInt(self.option()),
                    Method::ToFloat => Op::ToFloat,
                    Method::Truncate => Op::Truncate,
                    Method::Floor => Op::Floor,
                    Method::Ceil => Op::Ceil,
                    Method::Round => Op::Round,
                    Method::Sqrt => Op::Sqrt,
                    Method::Math(function) => Op::Math(*function),
                    Method::Abs => Op::Abs,
                    Method::ParseFloat => Op::ParseFloat(self.option()),
                    Method::Trim => Op::Trim,
                    Method::ToUpper => Op::ToUpper,
                    Method::ToLower => Op::ToLower,
                    Method::Keys => Op::Keys,
                    Method::Values => Op::Values,
                    Method::Contains
                    | Method::Get
                    | Method::Split
                    | Method::Join
                    | Method::Atan2
                    | Method::Pow
                    | Method::ParseInt => {
                        let [value] = args else {
                            panic!("the checker gives {method:?} one argument");
                        };
                        self.temps += 1;
                        self.expr(value);
                        self.temps -= 1;
                        match method {
                            Method::Contains => Op::Contains,
                            Method::Get => Op::Get(self.option()),
                            Method::Split => Op::Split,
                            Method::Atan2 => Op::Atan2,
                            Method::Pow => Op::Pow,
                            Method::ParseInt => Op::ParseIntIn(self.option()),
                            _ => Op::Join,
                        }
                    }
                    Method::User { .. }
                    | Method::Trait { .. }
                    | Method::Push
                    | Method::Pop
                    | Method::Sort
                    | Method::Reverse
                    | Method::Insert
                    | Method::Remove => unreachable!(),
                }
            }
        };
        self.chunk.emit(op, pos);
        self.drop_temporaries(outer, pos);
    }

    fn option(&self) -> Rc<EnumDef> {
        self.builtin_enum(OPTION)
    }

    fn builtin_enum(&self, name: &str) -> Rc<EnumDef> {
        let found = self.declared.enums.iter().find(|def| def.name == name);
        Rc::clone(found.expect("the prelude declares it"))
    }

    fn field(&self, pos: Pos) -> usize {
        *self.declared.resolved.fields.get(&pos).expect(RESOLVED)
    }

    // Leaves the indexes on the stack, counted in `temps`.
    fn place_path(&mut self, path: &[(Pos, Access)]) -> Vec<Step> {
        let mut steps = Vec::new();
        for (pos, step) in path {
            steps.push(match step {
                Access::Index(index) => {
                    self.expr(index);
                    self.temps += 1;
                    self.index_step(*pos)
                }
                Access::Field(_) => Step::Field(self.field(*pos)),
                Access::Slice { .. } | Access::Method { .. } => panic!("{NOT_A_PLACE}"),
            });
        }
        steps
    }

    fn index_step(&self, pos: Pos) -> Step {
        if self.declared.resolved.keys.contains(&pos) {
            Step::Key
        } else {
            Step::Index
        }
    }

    // The place is read before the value is evaluated. Each index is
    // evaluated once and kept in an unnamed local for both the read and the
    // write. A field needs no local, its place is known here.
    fn assign(&mut self, expr: &Expr) {
        if let ExprKind::AssignThrough {
            call,
            path,
            op,
            value,
        } = &expr.kind
        {
            return self.assign_through(call, path, op.as_ref(), value, expr.pos);
        }
        if let ExprKind::AssignParts { target, value } = &expr.kind {
            self.expr(value);
            self.chunk.emit(Op::DefineLocal, value.pos);
            let slot = self.locals.len();
            self.locals.push(String::new());
            self.assign_parts(target, slot, &[]);
            self.chunk.emit(Op::DropLocals(1), expr.pos);
            self.locals.pop();
            return;
        }
        let ExprKind::Assign {
            name,
            deref,
            path,
            op,
            value,
        } = &expr.kind
        else {
            panic!("only an assignment is assigned");
        };
        let slot = self.local(name).expect(RESOLVED);
        if let Some(op) = op {
            let is_ref = self.refs.contains(&slot);
            return self.compound(slot, is_ref, path, op, value, expr.pos);
        }
        // `r = &mut b` points `r` at another place.
        if !deref && path.is_empty() && self.refs.contains(&slot) {
            self.arg(value);
            self.chunk.emit(Op::SetLocal(slot), expr.pos);
            return;
        }
        self.expr(value);
        self.temps += 1;
        let path = self.place_path(path);
        self.temps -= indexes(&path) + 1;
        let op = if path.is_empty() && !self.refs.contains(&slot) {
            Op::SetLocal(slot)
        } else {
            Op::SetPlace { slot, path }
        };
        self.chunk.emit(op, expr.pos);
    }

    // Assigns the parts of the value in `slot`, where `path` leads to those
    // of `target`.
    fn assign_parts(&mut self, target: &Target, slot: usize, path: &[usize]) {
        match target {
            Target::Skip => {}
            Target::Place(assignment) => {
                self.load(slot, path, assignment.pos);
                self.chunk.emit(Op::DefineLocal, assignment.pos);
                self.locals.push(PART.to_string());
                self.assign(assignment);
                self.chunk.emit(Op::DropLocals(1), assignment.pos);
                self.locals.pop();
            }
            Target::Tuple(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.assign_parts(item, slot, &[path, &[i]].concat());
                }
            }
        }
    }

    // `*f(a) = v` and `f(a).x = v`, which keep the reference that the call
    // returns in a local without a name for `SetPlace` to write through. As
    // in other assignments, `=` evaluates the value first, and `+=` reads
    // the place first.
    fn assign_through(
        &mut self,
        call: &Expr,
        path: &[(Pos, Access)],
        op: Option<&(BinaryOp, Pos)>,
        value: &Expr,
        pos: Pos,
    ) {
        let outer = self.locals.len();
        match op {
            None => {
                self.expr(value);
                self.temps += 1;
                let slot = self.hold_ref(call);
                let path = self.place_path(path);
                self.temps -= indexes(&path) + 1;
                self.chunk.emit(Op::SetPlace { slot, path }, pos);
            }
            Some(op) => {
                // A struct that the call returns holds the reference in a
                // field, which `compound` reads through.
                let is_ref = self.ref_call(call);
                let slot = self.hold_ref(call);
                self.compound(slot, is_ref, path, op, value, pos);
            }
        }
        self.drop_temporaries(outer, pos);
    }

    // Puts the reference that `call` returns, or the struct that holds one,
    // into a local without a name, which leads `Op::Ref` and the ops that
    // change a place through it.
    fn hold_ref(&mut self, call: &Expr) -> usize {
        self.arg(call);
        self.define_hidden(call.pos);
        self.locals.len() - 1
    }

    // `slot` holds the variable, or a reference to the place if `is_ref`.
    fn compound(
        &mut self,
        slot: usize,
        is_ref: bool,
        path: &[(Pos, Access)],
        (op, op_pos): &(BinaryOp, Pos),
        value: &Expr,
        pos: Pos,
    ) {
        let mut steps = Vec::new();
        for (step_pos, step) in path {
            steps.push(match step {
                Access::Index(index) => {
                    self.expr(index);
                    self.chunk.emit(Op::DefineLocal, *step_pos);
                    self.locals.push(String::new());
                    self.index_step(*step_pos)
                }
                Access::Field(_) => Step::Field(self.field(*step_pos)),
                Access::Slice { .. } | Access::Method { .. } => panic!("{NOT_A_PLACE}"),
            });
        }
        let depth = indexes(&steps);
        let first = self.locals.len() - depth;
        self.read_for_compound(slot, is_ref, path, &steps, first, pos);
        self.temps += 1;
        self.expr(value);
        self.temps -= 1;
        let appends = self.declared.resolved.appends.contains(op_pos);
        if !appends {
            self.chunk.emit(Op::Binary(op.clone()), *op_pos);
        }
        if steps.is_empty() && !is_ref && !appends {
            self.chunk.emit(Op::SetLocal(slot), pos);
            return;
        }
        for local in first..first + depth {
            self.chunk.emit(Op::GetLocal(local), pos);
        }
        self.chunk.emit(
            if appends {
                Op::Append { slot, path: steps }
            } else {
                Op::SetPlace { slot, path: steps }
            },
            pos,
        );
        if depth > 0 {
            self.chunk.emit(Op::DropLocals(depth), pos);
            self.locals.truncate(first);
        }
    }

    // Puts the value that `steps` lead to from the variable on the stack, with
    // the indexes in the locals from `first` on.
    fn read_for_compound(
        &mut self,
        slot: usize,
        is_ref: bool,
        path: &[(Pos, Access)],
        steps: &[Step],
        first: usize,
        pos: Pos,
    ) {
        let is_index = |step: &Step| matches!(step, Step::Index | Step::Key);
        let refs = &self.declared.resolved.ref_fields;
        if let Some(before) = steps.iter().position(is_index)
            && indexes(steps) == 1
            && !path.iter().any(|(pos, _)| refs.contains_key(pos))
        {
            let fields = steps.iter().filter_map(|step| match step {
                Step::Field(field) => Some(*field),
                Step::Index | Step::Key => None,
            });
            let op = Op::GetItem {
                slot,
                before,
                fields: fields.collect(),
            };
            self.chunk.emit(Op::GetLocal(first), path[before].0);
            self.chunk.emit(op, path[before].0);
            return;
        }
        let field = match steps.first() {
            Some(&Step::Field(field)) => Some(field),
            _ => None,
        };
        if let Some(field) = field {
            self.chunk.emit(Op::GetField { slot, field }, pos);
        } else {
            self.chunk.emit(Op::GetLocal(slot), pos);
            if is_ref {
                self.chunk.emit(Op::Load, pos);
            }
        }
        let mut next = first;
        for (i, ((step_pos, _), step)) in path.iter().zip(steps).enumerate() {
            match step {
                Step::Index | Step::Key => {
                    self.chunk.emit(Op::GetLocal(next), *step_pos);
                    self.chunk.emit(Op::Index, *step_pos);
                    next += 1;
                }
                Step::Field(place) => {
                    if i > 0 {
                        self.chunk.emit(Op::Field(*place), *step_pos);
                    }
                    self.load_field(*step_pos, false);
                }
            }
        }
    }

    fn innermost_loop(&mut self) -> &mut Loop {
        self.loops
            .last_mut()
            .expect("the parser rejects break and continue outside a loop")
    }

    // With `keep_value` the value on the top of the stack stays there. If
    // there are others to drop under it, it waits in a local meanwhile.
    fn leave_loop_body(&mut self, keep_value: bool, pos: Pos) {
        let innermost = self.innermost_loop();
        let (temps, locals) = (innermost.temps, innermost.locals);
        let mut count = self.locals.len() - locals;
        let aside = keep_value && self.temps > temps;
        if aside {
            self.chunk.emit(Op::DefineLocal, pos);
            count += 1;
        }
        for _ in temps..self.temps {
            self.chunk.emit(Op::Pop, pos);
        }
        if aside {
            self.chunk.emit(Op::GetLocal(self.locals.len()), pos);
        }
        if count > 0 {
            self.chunk.emit(Op::DropLocals(count), pos);
        }
    }

    // The left operand is already on the stack. The checker ensures both
    // operands are bools, so every operand can go through `JumpIfFalse`.
    fn logical(&mut self, op: &LogicalOp, right: &Expr, pos: Pos) {
        let mut to_false = Vec::new();
        let mut to_true = Vec::new();

        let left_false = self.chunk.emit(Op::JumpIfFalse(0), pos);
        match op {
            LogicalOp::And => to_false.push(left_false),
            LogicalOp::Or => {
                to_true.push(self.chunk.emit(Op::Jump(0), pos));
                self.chunk.patch_jump(left_false);
            }
        }

        self.expr(right);
        to_false.push(self.chunk.emit(Op::JumpIfFalse(0), pos));
        to_true.push(self.chunk.emit(Op::Jump(0), pos));

        for jump in to_false {
            self.chunk.patch_jump(jump);
        }
        self.chunk.emit(Op::Bool(false), pos);
        let to_end = self.chunk.emit(Op::Jump(0), pos);
        for jump in to_true {
            self.chunk.patch_jump(jump);
        }
        self.chunk.emit(Op::Bool(true), pos);
        self.chunk.patch_jump(to_end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::BinaryOp::{Add, Mul};
    use crate::checker::{Env, check};
    use crate::lexer::{Format, tokenize};
    use crate::parser::Parser;

    fn code(input: &str) -> Vec<Op> {
        let program = Parser::new(tokenize(input).unwrap()).parse().unwrap();
        let checked = check(&program, &Env::default());
        assert_eq!(checked.errors, []);
        compile(&program, &checked.resolved, &Scope::default())
            .main
            .chunk
            .code
            .clone()
    }

    // The code of the first function declared in `input`.
    fn function_code(input: &str) -> Vec<Op> {
        let program = Parser::new(tokenize(input).unwrap()).parse().unwrap();
        let checked = check(&program, &Env::default());
        assert_eq!(checked.errors, []);
        let bytecode = compile(&program, &checked.resolved, &Scope::default());
        bytecode.functions[0].chunk.code.clone()
    }

    #[test]
    fn arithmetic_is_postfix() {
        assert_eq!(
            code("1 + 2 * 3"),
            [
                Op::Int(1),
                Op::Int(2),
                Op::Int(3),
                Op::Binary(Mul),
                Op::Binary(Add)
            ]
        );
    }

    #[test]
    fn statement_pops_its_value() {
        assert_eq!(code("1; true"), [Op::Int(1), Op::Pop, Op::Bool(true)]);
    }

    #[test]
    fn if_else_jumps() {
        assert_eq!(
            code("if true { 1 } else { 2 }"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(4),
                Op::Int(1),
                Op::Jump(5),
                Op::Int(2)
            ]
        );
    }

    #[test]
    fn if_without_else_is_unit() {
        assert_eq!(
            code("if true { 1; }"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(6),
                Op::Int(1),
                Op::Pop,
                Op::Unit,
                Op::Jump(7),
                Op::Unit
            ]
        );
    }

    #[test]
    fn constants_go_first_in_the_order_they_need() {
        assert_eq!(
            code("A; const A: int = B; const B: int = 1;"),
            [
                Op::Int(1),
                Op::DefineConstant,
                Op::GetConstant(0),
                Op::DefineConstant,
                Op::GetConstant(1),
                Op::Pop,
            ]
        );
    }

    #[test]
    fn break_keeps_its_value_over_what_it_drops() {
        assert_eq!(
            code("loop { let a = 1; 2 + break a; }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::Pop,
                Op::GetLocal(1),
                Op::DropLocals(2),
                Op::Jump(15),
                Op::Binary(BinaryOp::Add),
                Op::Pop,
                Op::Unit,
                Op::DropLocals(1),
                Op::Pop,
                Op::Jump(0),
            ]
        );
    }

    #[test]
    fn while_let_drops_the_value_on_each_pass() {
        assert_eq!(
            code("while let n = 1 { if n > 0 { break; } }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::Int(0),
                Op::Binary(BinaryOp::Gt),
                Op::JumpIfFalse(13),
                Op::DropLocals(2),
                Op::Jump(18),
                Op::Pop,
                Op::Unit,
                Op::Jump(14),
                Op::Unit,
                Op::Pop,
                Op::DropLocals(2),
                Op::Jump(0),
                Op::DropLocals(1),
                Op::Unit
            ]
        );
    }

    #[test]
    fn if_let_binds_in_first_branch() {
        assert_eq!(
            code("if let 1 | 2 = 3 { 4 } else { 5 }"),
            [
                Op::Int(3),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(1),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(7),
                Op::Jump(11),
                Op::GetLocal(0),
                Op::Int(2),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(14),
                Op::Int(4),
                Op::DropLocals(1),
                Op::Jump(16),
                Op::DropLocals(1),
                Op::Int(5)
            ]
        );
        assert_eq!(
            code("if let n = 1 { n; }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::Pop,
                Op::Unit,
                Op::DropLocals(2),
                Op::Jump(11),
                Op::DropLocals(1),
                Op::Unit
            ]
        );
    }

    #[test]
    fn parts_are_assigned_from_one_value() {
        assert_eq!(
            code("let mut a = 1; (a, _) = (2, 3);"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::Int(3),
                Op::Tuple(2),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::Field(0),
                Op::DefineLocal,
                Op::GetLocal(2),
                Op::SetLocal(0),
                Op::DropLocals(1),
                Op::DropLocals(1),
            ]
        );
    }

    #[test]
    fn each_failed_condition_drops_the_locals_before_it() {
        assert_eq!(
            code("if true && let 1 = 2 && let n = 3 && false { n; }"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(22),
                Op::Int(2),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(1),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(21),
                Op::Int(3),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::DefineLocal,
                Op::Bool(false),
                Op::JumpIfFalse(19),
                Op::GetLocal(2),
                Op::Pop,
                Op::Unit,
                Op::DropLocals(3),
                Op::Jump(23),
                Op::DropLocals(1),
                Op::DropLocals(1),
                Op::DropLocals(1),
                Op::Unit
            ]
        );
    }

    #[test]
    fn and_short_circuits() {
        assert_eq!(
            code("true && false"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(5),
                Op::Bool(false),
                Op::JumpIfFalse(5),
                Op::Jump(7),
                Op::Bool(false),
                Op::Jump(8),
                Op::Bool(true)
            ]
        );
    }

    #[test]
    fn or_short_circuits() {
        assert_eq!(
            code("true || false"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(3),
                Op::Jump(8),
                Op::Bool(false),
                Op::JumpIfFalse(6),
                Op::Jump(8),
                Op::Bool(false),
                Op::Jump(9),
                Op::Bool(true)
            ]
        );
    }

    #[test]
    fn top_level_let_defines_local() {
        assert_eq!(
            code("let mut x = 1; x = x + 2;"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(2),
                Op::Binary(Add),
                Op::SetLocal(0)
            ]
        );
    }

    #[test]
    fn shadowing_gets_new_slot() {
        assert_eq!(
            code("let x = 1; let x = 2; x"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::DefineLocal,
                Op::GetLocal(1)
            ]
        );
    }

    #[test]
    fn block_locals_follow_top_level_ones() {
        assert_eq!(
            code("let x = 1; { let mut y = x; y = 2; y }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::Int(2),
                Op::SetLocal(1),
                Op::GetLocal(1),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn nested_blocks_number_locals_from_outer() {
        assert_eq!(
            code("{ let a = 1; { let b = 2; a + b } }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::GetLocal(1),
                Op::Binary(Add),
                Op::DropLocals(1),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn while_jumps_back_to_condition() {
        assert_eq!(
            code("let mut x = true; while x { x = false; }"),
            [
                Op::Bool(true),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::JumpIfFalse(9),
                Op::Bool(false),
                Op::SetLocal(0),
                Op::Unit,
                Op::Pop,
                Op::Jump(2),
                Op::Unit,
            ]
        );
    }

    #[test]
    fn break_pops_temporaries() {
        assert_eq!(
            code("while true { 1 + break; }"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(10),
                Op::Int(1),
                Op::Pop,
                Op::Jump(10),
                Op::Binary(Add),
                Op::Pop,
                Op::Unit,
                Op::Pop,
                Op::Jump(0),
                Op::Unit,
            ]
        );
    }

    #[test]
    fn continue_drops_locals() {
        assert_eq!(
            code("while true { let a = 1; continue; }"),
            [
                Op::Bool(true),
                Op::JumpIfFalse(11),
                Op::Int(1),
                Op::DefineLocal,
                Op::DropLocals(1),
                Op::Jump(0),
                Op::Pop,
                Op::Unit,
                Op::DropLocals(1),
                Op::Pop,
                Op::Jump(0),
                Op::Unit,
            ]
        );
    }

    // The counter goes up to the last int of the range, which `..` and `..=`
    // both give, and checks that it is below it before the increment.
    #[test]
    fn for_keeps_counter_and_last_in_locals() {
        assert_eq!(
            code("for _ in 0..3 {}"),
            [
                Op::Int(0),
                Op::Int(3),
                Op::Range(false),
                Op::Bounds,
                Op::DefineLocal,
                Op::DefineLocal,
                Op::NextInt {
                    counter: 0,
                    target: 11
                },
                Op::Unit,
                Op::Pop,
                Op::DropLocals(1),
                Op::Jump(6),
                Op::DropLocals(2),
                Op::Unit,
            ]
        );
        let mut inclusive = code("for _ in 0..3 {}");
        inclusive[2] = Op::Range(true);
        assert_eq!(code("for _ in 0..=3 {}"), inclusive);
    }

    #[test]
    fn continue_in_for_jumps_to_the_next_step() {
        assert_eq!(
            code("for _ in 0..3 { continue; }"),
            [
                Op::Int(0),
                Op::Int(3),
                Op::Range(false),
                Op::Bounds,
                Op::DefineLocal,
                Op::DefineLocal,
                Op::NextInt {
                    counter: 0,
                    target: 14
                },
                Op::DropLocals(1),
                Op::Jump(6),
                Op::Pop,
                Op::Unit,
                Op::Pop,
                Op::DropLocals(1),
                Op::Jump(6),
                Op::DropLocals(2),
                Op::Unit,
            ]
        );
    }

    #[test]
    fn for_over_array_keeps_a_hidden_copy() {
        assert_eq!(
            code("for _ in [7] {}"),
            [
                Op::Int(7),
                Op::Array(1),
                Op::DefineLocal,
                Op::Int(0),
                Op::DefineLocal,
                Op::NextItem {
                    items: 0,
                    target: 10
                },
                Op::Unit,
                Op::Pop,
                Op::DropLocals(1),
                Op::Jump(5),
                Op::DropLocals(2),
                Op::Unit,
            ]
        );
    }

    #[test]
    fn call_pushes_callee_then_arguments() {
        assert_eq!(
            code("fn add(a: int, b: int) -> int { a + b } add(1, 2)"),
            [Op::Function(0), Op::Int(1), Op::Int(2), Op::Call(2)]
        );
    }

    #[test]
    fn nested_functions_are_separate() {
        assert_eq!(
            code("{ fn f() -> int { 1 } f() } + { fn f() -> int { 2 } f() }"),
            [
                Op::Function(0),
                Op::Call(0),
                Op::Function(1),
                Op::Call(0),
                Op::Binary(Add)
            ]
        );
    }

    // The borrowed value goes into a local without a name until the call
    // returns.
    #[test]
    fn borrowing_a_temporary() {
        assert_eq!(
            code("fn f(x: &int) {} f(&1)"),
            [
                Op::Function(0),
                Op::Int(1),
                Op::DefineLocal,
                Op::Ref {
                    slot: 0,
                    path: vec![]
                },
                Op::Call(1),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn reference_is_pointed_elsewhere() {
        assert_eq!(
            code("let mut a = 1; let mut b = 2; let mut r = &mut a; r = &mut b;"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::DefineLocal,
                Op::Ref {
                    slot: 0,
                    path: vec![]
                },
                Op::DefineLocal,
                Op::Ref {
                    slot: 1,
                    path: vec![]
                },
                Op::SetLocal(2)
            ]
        );
    }

    #[test]
    fn function_body_starts_with_parameters() {
        let program =
            Parser::new(tokenize("fn add(a: int, b: int) -> int { let c = a + b; c }").unwrap())
                .parse()
                .unwrap();
        let bytecode = compile(&program, &Resolved::default(), &Scope::default());
        assert_eq!(
            bytecode.functions[0].chunk.code,
            [
                Op::GetLocal(0),
                Op::GetLocal(1),
                Op::Binary(Add),
                Op::DefineLocal,
                Op::GetLocal(2),
                Op::DropLocals(1),
                Op::Return
            ]
        );
    }

    #[test]
    fn try_returns_other_variants() {
        // The variant that goes on is found by its name, not its place.
        let code = function_code(
            "enum Result<T, E> { Err(E), Ok(T) }
             fn f(r: Result<int, str>) -> Result<int, str> { r?; r }",
        );
        assert_eq!(
            code[..4],
            [
                Op::GetLocal(0),
                Op::Try { ok: 1, target: 3 },
                Op::Return,
                Op::Pop
            ]
        );
    }

    #[test]
    fn interpolation_formats_its_parts() {
        assert_eq!(
            code(r#""a{1}{true}""#),
            [
                Op::Str(Rc::new("a".into())),
                Op::Int(1),
                Op::Bool(true),
                Op::Format(3)
            ]
        );
        assert_eq!(code(r#""a\{1}""#), [Op::Str(Rc::new("a{1}".into()))]);
        let format = Format {
            fill: None,
            width: 5,
            decimals: None,
            exponent: false,
            base: None,
        };
        assert_eq!(
            code(r#""{1:5}""#),
            [Op::Int(1), Op::Write(format), Op::Format(1)]
        );
    }

    #[test]
    fn floats() {
        assert_eq!(
            code("1.5 + 2.0"),
            [Op::Float(1.5), Op::Float(2.0), Op::Binary(Add)]
        );
    }

    #[test]
    fn float_conversions() {
        assert_eq!(
            code("1.to_float().to_int()"),
            [Op::Int(1), Op::ToFloat, Op::Truncate]
        );
    }

    #[test]
    fn float_math() {
        assert_eq!(
            code("1.5.floor().ceil().round().sqrt().abs()"),
            [
                Op::Float(1.5),
                Op::Floor,
                Op::Ceil,
                Op::Round,
                Op::Sqrt,
                Op::Abs
            ]
        );
    }

    #[test]
    fn args_compiles_to_instruction() {
        assert_eq!(code("args()"), [Op::Args]);
    }

    #[test]
    fn field_of_a_variable_is_read_at_once() {
        let ops = code("let t = ((1, 2), 3); t.0.1");
        assert_eq!(
            ops[6..8],
            [Op::GetField { slot: 0, field: 0 }, Op::Field(1)]
        );
    }

    #[test]
    fn item_of_a_variable_is_read_at_once() {
        let item = |before, fields: &[usize]| Op::GetItem {
            slot: 0,
            before,
            fields: fields.to_vec(),
        };
        for (input, expected) in [
            ("let a = [1]; a[0]", item(0, &[])),
            (
                "let a = [(1, (2, 3))]; a[a.len() - 1].1.0",
                item(0, &[1, 0]),
            ),
            ("let t = (1, [(2, 3)]); t.1[0].0", item(1, &[1, 0])),
            ("let mut a = [(1, 2)]; a[0].1 += 1;", item(0, &[1])),
        ] {
            let ops = code(input);
            assert!(ops.contains(&expected), "{input}: {ops:?}");
            assert!(!ops.contains(&Op::Index), "{input}: {ops:?}");
        }
        // The variable is read before an index that may change it.
        let ops = code("let mut a = [1]; a[{ a = [2]; 0 }]");
        assert!(ops.contains(&Op::Index), "{ops:?}");
    }

    #[test]
    fn adding_to_a_string_appends() {
        let ops = code("let mut s = \"\"; s += \"a\"; let mut n = 0; n += 1;");
        let append = Op::Append {
            slot: 0,
            path: vec![],
        };
        assert_eq!(ops.iter().filter(|op| **op == append).count(), 1);
        assert_eq!(
            (ops.iter())
                .filter(|op| matches!(op, Op::Binary(_)))
                .count(),
            1
        );
    }

    #[test]
    fn panic_compiles_to_instruction() {
        assert_eq!(
            code("panic(\"a\")"),
            [Op::Str(Rc::new("a".into())), Op::Panic]
        );
    }

    #[test]
    fn read_line_compiles_to_instruction() {
        let code = code("enum Option<T> { None, Some(T) } read_line()");
        assert!(matches!(&code[..], [Op::ReadLine(def)] if def.name == "Option"));
    }

    #[test]
    fn print_compiles_to_instruction() {
        assert_eq!(code("print(1)"), [Op::Int(1), Op::Print]);
    }

    #[test]
    fn array_and_index() {
        assert_eq!(
            code("[1, 2][0]"),
            [Op::Int(1), Op::Int(2), Op::Array(2), Op::Int(0), Op::Index]
        );
    }

    #[test]
    fn map_and_index() {
        assert_eq!(
            code("[1: 2, 3: 4][3]"),
            [
                Op::Int(1),
                Op::Int(2),
                Op::Int(3),
                Op::Int(4),
                Op::Map(2),
                Op::Int(3),
                Op::Index
            ]
        );
        assert_eq!(
            code("[1: 2].keys()"),
            [Op::Int(1), Op::Int(2), Op::Map(1), Op::Keys]
        );
    }

    #[test]
    fn struct_literal_keeps_written_order() {
        let def = Rc::new(StructDef {
            name: "P".to_string(),
            fields: vec!["x".to_string(), "y".to_string()],
        });
        assert_eq!(
            code("struct P { x: int, y: int } P { y: 2, x: 1 }"),
            [
                Op::Int(2),
                Op::Int(1),
                Op::Struct {
                    def,
                    fields: vec![1, 0]
                }
            ]
        );
    }

    #[test]
    fn field_is_read_by_place() {
        let def = Rc::new(StructDef {
            name: "P".to_string(),
            fields: vec!["x".to_string(), "y".to_string()],
        });
        assert_eq!(
            code("struct P { x: int, y: int } P { x: 1, y: 2 }.y"),
            [
                Op::Int(1),
                Op::Int(2),
                Op::Struct {
                    def,
                    fields: vec![0, 1]
                },
                Op::Field(1)
            ]
        );
    }

    #[test]
    fn index_assignment() {
        assert_eq!(
            code("let mut a = [[1]]; a[0][0] = 2;"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Array(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::Int(0),
                Op::Int(0),
                Op::SetPlace {
                    slot: 0,
                    path: vec![Step::Index, Step::Index]
                }
            ]
        );
    }

    #[test]
    fn key_assignment() {
        assert_eq!(
            code("let mut m = [[1]: [1: 2]]; m[[1]][3] = 4;"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Int(1),
                Op::Int(2),
                Op::Map(1),
                Op::Map(1),
                Op::DefineLocal,
                Op::Int(4),
                Op::Int(1),
                Op::Array(1),
                Op::Int(3),
                Op::SetPlace {
                    slot: 0,
                    path: vec![Step::Key, Step::Key]
                }
            ]
        );
    }

    #[test]
    fn field_assignment() {
        assert_eq!(
            code("struct P { x: int, y: int } let mut p = P { x: 1, y: 2 }; p.y = 3; p"),
            [
                Op::Int(1),
                Op::Int(2),
                Op::Struct {
                    def: Rc::new(StructDef {
                        name: "P".to_string(),
                        fields: vec!["x".to_string(), "y".to_string()],
                    }),
                    fields: vec![0, 1]
                },
                Op::DefineLocal,
                Op::Int(3),
                Op::SetPlace {
                    slot: 0,
                    path: vec![Step::Field(1)]
                },
                Op::GetLocal(0)
            ]
        );
    }

    #[test]
    fn method_call() {
        assert_eq!(
            code("struct P {} impl P { fn f(self, n: int) -> P { self } } P {}.f(1).f(2)"),
            [
                Op::Function(0),
                Op::Function(0),
                Op::Struct {
                    def: Rc::new(StructDef {
                        name: "P".to_string(),
                        fields: vec![],
                    }),
                    fields: vec![]
                },
                Op::Int(1),
                Op::Call(2),
                Op::Int(2),
                Op::Call(2)
            ]
        );
    }

    #[test]
    fn compound_assignment_reads_then_writes() {
        assert_eq!(
            code("let mut x = 1; x += 2;"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(2),
                Op::Binary(Add),
                Op::SetLocal(0)
            ]
        );
    }

    #[test]
    fn compound_index_assignment_keeps_indexes_in_locals() {
        assert_eq!(
            code("let mut a = [[1]]; a[0][1] *= 2;"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Array(1),
                Op::DefineLocal,
                Op::Int(0),
                Op::DefineLocal,
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::GetLocal(1),
                Op::Index,
                Op::GetLocal(2),
                Op::Index,
                Op::Int(2),
                Op::Binary(Mul),
                Op::GetLocal(1),
                Op::GetLocal(2),
                Op::SetPlace {
                    slot: 0,
                    path: vec![Step::Index, Step::Index]
                },
                Op::DropLocals(2)
            ]
        );
    }

    #[test]
    fn push_compiles_to_instruction() {
        assert_eq!(
            code("let mut a = [[1]]; a[0].push(2);"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Array(1),
                Op::DefineLocal,
                Op::Int(0),
                Op::Int(2),
                Op::Push {
                    slot: 0,
                    path: vec![Step::Index]
                },
                Op::Pop
            ]
        );
    }

    #[test]
    fn assignment_expression_gives_unit() {
        assert_eq!(
            code("let mut x = 1; let y = x = 2;"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::Int(2),
                Op::SetLocal(0),
                Op::Unit,
                Op::DefineLocal
            ]
        );
    }

    #[test]
    fn tuple_compiles_to_instructions() {
        assert_eq!(
            code("(1, 2).1"),
            [Op::Int(1), Op::Int(2), Op::Tuple(2), Op::Field(1)]
        );
    }

    #[test]
    fn pop_compiles_to_instruction() {
        let option = EnumDef {
            name: "Option".to_string(),
            variants: vec![("None".to_string(), vec![]), ("Some".to_string(), vec![])],
        };
        assert_eq!(
            code("enum Option<T> { None, Some(T) } let mut a = [[1]]; a[0].pop();"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Array(1),
                Op::DefineLocal,
                Op::Int(0),
                Op::ArrayPop {
                    slot: 0,
                    path: vec![Step::Index],
                    option: Rc::new(option)
                },
                Op::Pop
            ]
        );
    }

    #[test]
    fn slice_pushes_only_given_bounds() {
        assert_eq!(
            code(r#""abc"[1..][..2][..]"#),
            [
                Op::Str(Rc::new("abc".into())),
                Op::Int(1),
                Op::Slice {
                    start: true,
                    end: false
                },
                Op::Int(2),
                Op::Slice {
                    start: false,
                    end: true
                },
                Op::Slice {
                    start: false,
                    end: false
                }
            ]
        );
    }

    #[test]
    fn len_compiles_to_instruction() {
        assert_eq!(
            code(r#""a".len()"#),
            [Op::Str(Rc::new("a".into())), Op::Len]
        );
    }

    #[test]
    fn bytes_compiles_to_instruction() {
        assert_eq!(
            code(r#""a".bytes()"#),
            [Op::Str(Rc::new("a".into())), Op::Bytes]
        );
        assert_eq!(
            code(r#""a".bytes().len()"#),
            [Op::Str(Rc::new("a".into())), Op::Bytes, Op::Len]
        );
    }

    #[test]
    fn char_methods_compile_to_instructions() {
        assert_eq!(
            code("'a'.is_digit() || 'a'.is_space()")[..2],
            [Op::Char('a'), Op::IsDigit]
        );
        let ops = code("'a'.is_alpha(); 'a'.to_int()");
        assert!(ops.contains(&Op::IsAlpha));
        assert!(ops.contains(&Op::ToInt));
    }

    #[test]
    fn sort_and_reverse_change_the_variable() {
        let ops = code("let mut a = [1]; a.sort(); a.reverse();");
        assert!(ops.contains(&Op::Sort {
            slot: 0,
            path: vec![]
        }));
        assert!(ops.contains(&Op::Reverse {
            slot: 0,
            path: vec![]
        }));
    }

    #[test]
    fn string_methods_compile_to_instructions() {
        assert_eq!(
            code("\" a\".trim().split(\",\")"),
            [
                Op::Str(Rc::new(" a".into())),
                Op::Trim,
                Op::Str(Rc::new(",".into())),
                Op::Split
            ]
        );
    }

    #[test]
    fn indexing_by_a_range_slices() {
        assert_eq!(
            code("[1][0..=1]"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::Int(0),
                Op::Int(1),
                Op::Range(true),
                Op::SliceBy
            ]
        );
        assert_eq!(
            code("(0..3).contains(1)"),
            [
                Op::Int(0),
                Op::Int(3),
                Op::Range(false),
                Op::Int(1),
                Op::Contains
            ]
        );
    }

    #[test]
    fn references_compile_to_instructions() {
        assert_eq!(
            code("fn f(x: &mut int) {} let mut a = [1]; f(&mut a[0]);"),
            [
                Op::Int(1),
                Op::Array(1),
                Op::DefineLocal,
                Op::Function(0),
                Op::Int(0),
                Op::Ref {
                    slot: 0,
                    path: vec![Step::Index]
                },
                Op::Call(1),
                Op::Pop
            ]
        );
        assert_eq!(
            function_code("fn f(x: &mut int) -> int { *x += 1; *x = 2; f(x) + *x }"),
            [
                Op::GetLocal(0),
                Op::Load,
                Op::Int(1),
                Op::Binary(BinaryOp::Add),
                Op::SetPlace {
                    slot: 0,
                    path: vec![]
                },
                Op::Int(2),
                Op::SetPlace {
                    slot: 0,
                    path: vec![]
                },
                Op::Function(0),
                Op::GetLocal(0),
                Op::Call(1),
                Op::GetLocal(0),
                Op::Load,
                Op::Binary(BinaryOp::Add),
                Op::Return
            ]
        );
    }

    #[test]
    fn match_tests_arms_in_order() {
        assert_eq!(
            code("match 1 { 2 => 3, n => n }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(2),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(8),
                Op::Int(3),
                Op::Jump(12),
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::DropLocals(1),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn match_tries_alternatives_and_guards() {
        assert_eq!(
            code("match 1 { 2 | 3 => 4, n if n > 0 => n, _ => 0 }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(2),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(7),
                Op::Jump(11),
                Op::GetLocal(0),
                Op::Int(3),
                Op::Binary(BinaryOp::Eq),
                Op::JumpIfFalse(13),
                Op::Int(4),
                Op::Jump(24),
                Op::GetLocal(0),
                Op::DefineLocal,
                Op::GetLocal(1),
                Op::Int(0),
                Op::Binary(BinaryOp::Gt),
                Op::JumpIfFalse(22),
                Op::GetLocal(1),
                Op::DropLocals(1),
                Op::Jump(24),
                Op::DropLocals(1),
                Op::Int(0),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn range_pattern_checks_only_finite_bounds() {
        assert_eq!(
            code("match 1 { 1..=5 => 1, ..0 => 2, _ => 3 }"),
            [
                Op::Int(1),
                Op::DefineLocal,
                Op::GetLocal(0),
                Op::Int(1),
                Op::Binary(BinaryOp::Ge),
                Op::JumpIfFalse(12),
                Op::GetLocal(0),
                Op::Int(5),
                Op::Binary(BinaryOp::Le),
                Op::JumpIfFalse(12),
                Op::Int(1),
                Op::Jump(19),
                Op::GetLocal(0),
                Op::Int(-1),
                Op::Binary(BinaryOp::Le),
                Op::JumpIfFalse(18),
                Op::Int(2),
                Op::Jump(19),
                Op::Int(3),
                Op::DropLocals(1)
            ]
        );
    }

    #[test]
    fn constants_in_patterns_are_read_from_their_places() {
        let ops = code("const A: int = 1; match 1 { A => 1, A..5 => 2, _ => 3 }");
        let compared: Vec<_> = (ops.windows(2))
            .filter(|ops| matches!(ops[1], Op::Binary(_)))
            .collect();
        assert_eq!(
            compared,
            [
                [Op::GetConstant(0), Op::Binary(BinaryOp::Eq)],
                [Op::GetConstant(0), Op::Binary(BinaryOp::Ge)],
                [Op::Int(5), Op::Binary(BinaryOp::Lt)],
            ]
        );
    }

    #[test]
    fn let_pattern_has_no_tests() {
        let ops = code("enum W { A(int) } let W::A(n) = W::A(1);");
        assert!(!ops.iter().any(|op| matches!(op, Op::IsVariant(_))));
        assert!(!ops.iter().any(|op| matches!(op, Op::JumpIfFalse(_))));
        // Only the last way of an alternative goes without tests.
        let ops = code("let (true | false) = true;");
        let tests = ops.iter().filter(|op| matches!(op, Op::JumpIfFalse(_)));
        assert_eq!(tests.count(), 1);
    }

    #[test]
    fn string_is_a_constant() {
        assert_eq!(
            code(r#""a" + "b""#),
            [
                Op::Str(Rc::new("a".into())),
                Op::Str(Rc::new("b".into())),
                Op::Binary(Add)
            ]
        );
    }

    #[test]
    fn positions_follow_code() {
        let program = Parser::new(tokenize("1 +\n  2").unwrap()).parse().unwrap();
        let bytecode = compile(&program, &Resolved::default(), &Scope::default());
        let positions: Vec<String> = bytecode
            .main
            .chunk
            .positions
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(positions, ["1:1", "2:3", "1:3"]);
    }

    #[test]
    fn trait_method_call() {
        let input = "trait A { fn a(self, n: int) -> int; } struct P {}
            impl A for P { fn a(self, n: int) -> int { n } }
            fn f<T: A>(x: T) -> int { x.a(5) }
            P {}.a(5) + f(P {})";
        let program = Parser::new(tokenize(input).unwrap()).parse().unwrap();
        let checked = check(&program, &Env::default());
        assert_eq!(checked.errors, []);
        let bytecode = compile(&program, &checked.resolved, &Scope::default());
        let f = bytecode.functions.iter().find(|f| f.name == "f").unwrap();
        let (of, name) = (Rc::from("A"), Rc::from("a"));
        assert_eq!(
            f.chunk.code,
            [
                Op::Unit,
                Op::GetLocal(0),
                Op::Int(5),
                Op::FindMethod { of, name, argc: 2 },
                Op::Call(2),
                Op::Return
            ]
        );
        // The type of the value is known here.
        let find = |op: &Op| matches!(op, Op::FindMethod { .. });
        assert!(!bytecode.main.chunk.code.iter().any(find));
    }

    #[test]
    fn assertions() {
        let assert = |op| Op::Assert(op);
        assert_eq!(
            code("assert(1 + 2 < 3)"),
            [
                Op::Int(1),
                Op::Int(2),
                Op::Binary(Add),
                Op::Int(3),
                assert(Some(BinaryOp::Lt)),
            ]
        );
        assert_eq!(code("assert(true)"), [Op::Bool(true), assert(None)]);
    }

    #[test]
    fn tests_are_left_out_of_a_run() {
        assert_eq!(code("test \"a\" { print(1); } 2"), [Op::Int(2)]);
        assert_eq!(code("test \"a\" { print(1); }"), []);
    }
}
