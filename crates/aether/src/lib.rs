use aeris_ast::{
    Block, ElseBranch, EnumDecl, Expr, FnDecl, Item, MatchArm, Pattern, Program, Stmt, StructDecl,
};
use aeris_lexer::{Lexer, TokenKind};
use aeris_parser::parse;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub token_count: usize,
    pub functions: Vec<String>,
    pub structs: Vec<String>,
    pub enums: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone)]
struct VarInfo {
    mutable: bool,
    used: bool,
    line: usize,
    column: usize,
}

pub fn analyze(source: &str) -> Report {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize();
    let token_count = tokens
        .iter()
        .filter(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Eof))
        .count();

    let mut diagnostics = Vec::new();
    for tok in &tokens {
        if let TokenKind::Error(err) = &tok.kind {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                message: err.clone(),
                line: tok.line,
                column: tok.column,
            });
        }
    }

    let program = match parse(source) {
        Ok(prog) => prog,
        Err(err) => {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                message: err.message,
                line: err.line,
                column: err.column,
            });
            return Report {
                token_count,
                functions: Vec::new(),
                structs: Vec::new(),
                enums: Vec::new(),
                diagnostics,
            };
        }
    };

    let mut analyzer = Analyzer::new();
    analyzer.check_program(&program);
    diagnostics.extend(analyzer.diagnostics);

    Report {
        token_count,
        functions: analyzer.function_names,
        structs: analyzer.struct_names,
        enums: analyzer.enum_names,
        diagnostics,
    }
}

struct Analyzer {
    scopes: Vec<HashMap<String, VarInfo>>,
    functions: HashMap<String, FnDecl>,
    structs: HashMap<String, StructDecl>,
    enums: HashMap<String, EnumDecl>,
    function_names: Vec<String>,
    struct_names: Vec<String>,
    enum_names: Vec<String>,
    builtins: HashSet<&'static str>,
    modules: HashSet<&'static str>,
    loop_depth: usize,
    fn_depth: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Analyzer {
    fn new() -> Self {
        let builtins = HashSet::from([
            "print", "input", "len", "str", "int", "float", "push", "split", "trim", "contains",
            "replace",
        ]);
        let modules = HashSet::from(["fs", "env", "json", "http", "net"]);

        Self {
            scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            structs: HashMap::new(),
            enums: HashMap::new(),
            function_names: Vec::new(),
            struct_names: Vec::new(),
            enum_names: Vec::new(),
            builtins,
            modules,
            loop_depth: 0,
            fn_depth: 0,
            diagnostics: Vec::new(),
        }
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            severity: Severity::Error,
            message: msg.into(),
            line: 1,
            column: 1,
        });
    }

    fn warning(&mut self, msg: impl Into<String>, line: usize, column: usize) {
        self.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            message: msg.into(),
            line,
            column,
        });
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            for (name, info) in scope {
                if !info.used && !name.starts_with('_') {
                    self.warning(format!("unused variable '{name}'"), info.line, info.column);
                }
            }
        }
    }

    fn define(&mut self, name: String, mutable: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name,
                VarInfo {
                    mutable,
                    used: false,
                    line: 1,
                    column: 1,
                },
            );
        }
    }

    fn mark_used(&mut self, name: &str) -> bool {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(info) = scope.get_mut(name) {
                info.used = true;
                return true;
            }
        }
        false
    }

    fn check_program(&mut self, program: &Program) {
        // First pass: register top-level functions, structs, and enums so forward references work.
        for item in &program.items {
            match item {
                Item::FnDecl(f) => {
                    if self.functions.contains_key(&f.name) {
                        self.error(format!("duplicate function '{}'", f.name));
                    } else {
                        self.functions.insert(f.name.clone(), f.clone());
                        self.function_names.push(f.name.clone());
                    }
                }
                Item::StructDecl(s) => {
                    if self.structs.contains_key(&s.name) {
                        self.error(format!("duplicate struct '{}'", s.name));
                    } else {
                        self.structs.insert(s.name.clone(), s.clone());
                        self.struct_names.push(s.name.clone());
                    }
                }
                Item::EnumDecl(e) => {
                    if self.enums.contains_key(&e.name) {
                        self.error(format!("duplicate enum '{}'", e.name));
                    } else {
                        self.enums.insert(e.name.clone(), e.clone());
                        self.enum_names.push(e.name.clone());
                    }
                }
                Item::Stmt(_) => {}
            }
        }

        // Second pass: validate declarations and statements.
        for item in &program.items {
            match item {
                Item::FnDecl(f) => self.check_fn(f),
                Item::StructDecl(s) => self.check_struct_decl(s),
                Item::EnumDecl(e) => self.check_enum_decl(e),
                Item::Stmt(stmt) => self.check_stmt(stmt),
            }
        }
    }

    fn check_struct_decl(&mut self, decl: &StructDecl) {
        let mut seen = HashSet::new();
        for field in &decl.fields {
            if !seen.insert(&field.name) {
                self.error(format!(
                    "duplicate field '{}' in struct '{}'",
                    field.name, decl.name
                ));
            }
        }
    }

    fn check_enum_decl(&mut self, decl: &EnumDecl) {
        let mut seen = HashSet::new();
        for variant in &decl.variants {
            if !seen.insert(&variant.name) {
                self.error(format!(
                    "duplicate variant '{}' in enum '{}'",
                    variant.name, decl.name
                ));
            }
        }
    }

    fn check_fn(&mut self, decl: &FnDecl) {
        self.fn_depth += 1;
        self.push_scope();
        for param in &decl.params {
            self.define(param.name.clone(), false);
        }
        self.check_block(&decl.body);
        self.pop_scope();
        self.fn_depth -= 1;
    }

    fn check_block(&mut self, block: &Block) {
        self.push_scope();
        for stmt in &block.stmts {
            self.check_stmt(stmt);
        }
        if let Some(tail) = &block.tail_expr {
            self.check_expr(tail);
        }
        self.pop_scope();
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.check_expr(value);
                self.define(name.clone(), false);
            }
            Stmt::Var { name, value, .. } => {
                self.check_expr(value);
                self.define(name.clone(), true);
            }
            Stmt::Assign { name, value } => {
                self.check_expr(value);
                let mut found = None;
                for scope in self.scopes.iter_mut().rev() {
                    if let Some(info) = scope.get_mut(name) {
                        info.used = true;
                        found = Some(info.mutable);
                        break;
                    }
                }
                match found {
                    None => self.error(format!("undefined variable '{name}'")),
                    Some(false) => self.error(format!(
                        "cannot assign to immutable binding '{name}' (declare with 'var')"
                    )),
                    Some(true) => {}
                }
            }
            Stmt::FieldAssign { target, value, .. } => {
                self.check_expr(target);
                self.check_expr(value);
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
            } => {
                self.check_expr(target);
                self.check_expr(index);
                self.check_expr(value);
            }
            Stmt::While { cond, body } => {
                self.check_expr(cond);
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
            }
            Stmt::For {
                var,
                iterable,
                body,
            } => {
                self.check_expr(iterable);
                self.loop_depth += 1;
                self.push_scope();
                self.define(var.clone(), false);
                self.check_block(body);
                self.pop_scope();
                self.loop_depth -= 1;
            }
            Stmt::Break => {
                if self.loop_depth == 0 {
                    self.error("'break' used outside of a loop");
                }
            }
            Stmt::Continue => {
                if self.loop_depth == 0 {
                    self.error("'continue' used outside of a loop");
                }
            }
            Stmt::Return(expr_opt) => {
                if self.fn_depth == 0 {
                    self.error("'return' used outside of a function");
                }
                if let Some(expr) = expr_opt {
                    self.check_expr(expr);
                }
            }
            Stmt::Expr(expr) => self.check_expr(expr),
        }
    }

    fn check_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::Nil => {}
            Expr::Ident(name) => {
                if !self.mark_used(name)
                    && !self.functions.contains_key(name)
                    && !self.builtins.contains(name.as_str())
                    && !self.modules.contains(name.as_str())
                {
                    self.error(format!("undefined identifier '{name}'"));
                }
            }
            Expr::Array(items) => {
                for item in items {
                    self.check_expr(item);
                }
            }
            Expr::StructInit { name, fields } => {
                if let Some(decl) = self.structs.get(name).cloned() {
                    let declared: HashSet<&str> =
                        decl.fields.iter().map(|f| f.name.as_str()).collect();
                    let mut provided = HashSet::new();
                    for (fname, fexpr) in fields {
                        self.check_expr(fexpr);
                        if !declared.contains(fname.as_str()) {
                            self.error(format!("unknown field '{fname}' on struct '{name}'"));
                        }
                        provided.insert(fname.as_str());
                    }
                    for req in &decl.fields {
                        if !provided.contains(req.name.as_str()) {
                            self.error(format!(
                                "missing field '{}' when initializing struct '{}'",
                                req.name, name
                            ));
                        }
                    }
                } else {
                    self.error(format!("unknown struct '{name}'"));
                    for (_, fexpr) in fields {
                        self.check_expr(fexpr);
                    }
                }
            }
            Expr::FieldAccess { target, .. } => {
                self.check_expr(target);
            }
            Expr::Index { target, index } => {
                self.check_expr(target);
                self.check_expr(index);
            }
            Expr::EnumVariant {
                enum_name,
                variant,
                args,
            } => {
                for arg in args {
                    self.check_expr(arg);
                }
                if let Some(decl) = self.enums.get(enum_name).cloned() {
                    if let Some(vdecl) = decl.variants.iter().find(|v| &v.name == variant) {
                        if vdecl.fields.len() != args.len() {
                            self.error(format!(
                                "enum variant '{enum_name}::{variant}' expects {} arguments, got {}",
                                vdecl.fields.len(),
                                args.len()
                            ));
                        }
                    } else {
                        self.error(format!(
                            "unknown variant '{variant}' on enum '{enum_name}'"
                        ));
                    }
                } else {
                    self.error(format!("unknown enum '{enum_name}'"));
                }
            }
            Expr::Range { start, end } => {
                self.check_expr(start);
                self.check_expr(end);
            }
            Expr::Unary { expr, .. } => self.check_expr(expr),
            Expr::Binary { left, right, .. } => {
                self.check_expr(left);
                self.check_expr(right);
            }
            Expr::Call { callee, args } => {
                for arg in args {
                    self.check_expr(arg);
                }
                if let Expr::Ident(name) = callee.as_ref()
                    && let Some(fn_decl) = self.functions.get(name).cloned()
                    && fn_decl.params.len() != args.len()
                {
                    self.error(format!(
                        "function '{name}' expects {} arguments, got {}",
                        fn_decl.params.len(),
                        args.len()
                    ));
                }
                self.check_expr(callee);
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.check_expr(cond);
                self.check_block(then_branch);
                if let Some(else_b) = else_branch {
                    match else_b {
                        ElseBranch::Block(b) => self.check_block(b),
                        ElseBranch::If(if_expr) => self.check_expr(if_expr),
                    }
                }
            }
            Expr::Match { scrutinee, arms } => {
                self.check_expr(scrutinee);
                for arm in arms {
                    self.check_match_arm(arm);
                }
            }
        }
    }

    fn check_match_arm(&mut self, arm: &MatchArm) {
        self.push_scope();
        match &arm.pattern {
            Pattern::Wildcard | Pattern::Int(_) | Pattern::Str(_) | Pattern::Bool(_) => {}
            Pattern::Ident(name) => {
                self.define(name.clone(), false);
            }
            Pattern::EnumVariant {
                enum_name,
                variant,
                bindings,
            } => {
                if let Some(decl) = self.enums.get(enum_name).cloned() {
                    if let Some(vdecl) = decl.variants.iter().find(|v| &v.name == variant) {
                        if vdecl.fields.len() != bindings.len() {
                            self.error(format!(
                                "pattern '{enum_name}::{variant}' binds {} fields, expected {}",
                                bindings.len(),
                                vdecl.fields.len()
                            ));
                        }
                    } else {
                        self.error(format!(
                            "unknown variant '{variant}' on enum '{enum_name}'"
                        ));
                    }
                } else {
                    self.error(format!("unknown enum '{enum_name}'"));
                }
                for b in bindings {
                    self.define(b.clone(), false);
                }
            }
        }
        self.check_expr(&arm.body);
        self.pop_scope();
    }
}