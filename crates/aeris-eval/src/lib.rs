use aeris_ast::{
    BinaryOp, Block, ElseBranch, EnumDecl, Expr, FnDecl, Item, MatchArm, Pattern, Program, Stmt,
    StructDecl, UnaryOp,
};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Nil,
    Fn(String),
    Module(String),
    Array(Arc<Mutex<Vec<Value>>>),
    Struct {
        name: String,
        fields: Arc<Mutex<BTreeMap<String, Value>>>,
    },
    Enum {
        enum_name: String,
        variant: String,
        args: Vec<Value>,
    },
    TcpListener(Arc<Mutex<TcpListener>>),
    TcpStream(Arc<Mutex<Option<TcpStream>>>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Nil, Value::Nil) => true,
            (Value::Fn(a), Value::Fn(b)) => a == b,
            (Value::Module(a), Value::Module(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => {
                Arc::ptr_eq(a, b) || *a.lock().unwrap() == *b.lock().unwrap()
            }
            (
                Value::Struct {
                    name: na,
                    fields: fa,
                },
                Value::Struct {
                    name: nb,
                    fields: fb,
                },
            ) => {
                na == nb && (Arc::ptr_eq(fa, fb) || *fa.lock().unwrap() == *fb.lock().unwrap())
            }
            (
                Value::Enum {
                    enum_name: ea,
                    variant: va,
                    args: aa,
                },
                Value::Enum {
                    enum_name: eb,
                    variant: vb,
                    args: ab,
                },
            ) => ea == eb && va == vb && aa == ab,
            (Value::TcpListener(a), Value::TcpListener(b)) => Arc::ptr_eq(a, b),
            (Value::TcpStream(a), Value::TcpStream(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(n) => write!(f, "{n}"),
            Value::Str(s) => write!(f, "{s}"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Nil => write!(f, "nil"),
            Value::Fn(name) => write!(f, "<fn {name}>"),
            Value::Module(name) => write!(f, "<module {name}>"),
            Value::Array(items) => {
                let guard = items.lock().unwrap();
                let rendered: Vec<String> = guard.iter().map(|v| v.to_string()).collect();
                write!(f, "[{}]", rendered.join(", "))
            }
            Value::Struct { name, fields } => {
                let guard = fields.lock().unwrap();
                let rendered: Vec<String> = guard
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect();
                write!(f, "{name} {{ {} }}", rendered.join(", "))
            }
            Value::Enum {
                enum_name,
                variant,
                args,
            } => {
                if args.is_empty() {
                    write!(f, "{enum_name}::{variant}")
                } else {
                    let rendered: Vec<String> = args.iter().map(|v| v.to_string()).collect();
                    write!(f, "{enum_name}::{variant}({})", rendered.join(", "))
                }
            }
            Value::TcpListener(_) => write!(f, "<tcp_listener>"),
            Value::TcpStream(_) => write!(f, "<tcp_stream>"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvalError {
    pub message: String,
}

impl EvalError {
    fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct Binding {
    value: Value,
    mutable: bool,
}

enum Flow {
    Normal(Value),
    Return(Value),
    Break,
    Continue,
}

pub struct Evaluator {
    scopes: Vec<HashMap<String, Binding>>,
    functions: HashMap<String, FnDecl>,
    structs: HashMap<String, StructDecl>,
    enums: HashMap<String, EnumDecl>,
}

impl Evaluator {
    pub fn new() -> Self {
        let mut ev = Self {
            scopes: vec![HashMap::new()],
            functions: HashMap::new(),
            structs: HashMap::new(),
            enums: HashMap::new(),
        };
        for mod_name in ["fs", "env", "json", "http", "net"] {
            ev.define_let(mod_name.to_string(), Value::Module(mod_name.to_string()));
        }
        ev
    }

    pub fn eval_program(&mut self, program: &Program) -> Result<Value, EvalError> {
        let mut last = Value::Nil;

        for item in &program.items {
            match item {
                Item::FnDecl(fn_decl) => {
                    self.functions.insert(fn_decl.name.clone(), fn_decl.clone());
                    self.define_var(fn_decl.name.clone(), Value::Fn(fn_decl.name.clone()));
                }
                Item::StructDecl(struct_decl) => {
                    self.structs
                        .insert(struct_decl.name.clone(), struct_decl.clone());
                }
                Item::EnumDecl(enum_decl) => {
                    self.enums.insert(enum_decl.name.clone(), enum_decl.clone());
                }
                Item::Stmt(stmt) => match self.eval_stmt(stmt)? {
                    Flow::Normal(v) => last = v,
                    Flow::Return(v) => return Ok(v),
                    Flow::Break | Flow::Continue => {
                        return Err(EvalError::new("break/continue outside loop"));
                    }
                },
            }
        }

        if matches!(last, Value::Nil) && self.functions.contains_key("main") {
            return self.call_user_fn("main", vec![]);
        }

        Ok(last)
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn define_let(&mut self, name: String, value: Value) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name,
                Binding {
                    value,
                    mutable: false,
                },
            );
        }
    }

    fn define_var(&mut self, name: String, value: Value) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(
                name,
                Binding {
                    value,
                    mutable: true,
                },
            );
        }
    }

    fn get_var(&self, name: &str) -> Result<Value, EvalError> {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return Ok(binding.value.clone());
            }
        }
        Err(EvalError::new(format!("undefined variable '{name}'")))
    }

    fn set_var(&mut self, name: &str, value: Value) -> Result<(), EvalError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(binding) = scope.get_mut(name) {
                if !binding.mutable {
                    return Err(EvalError::new(format!(
                        "cannot assign to immutable binding '{name}' (use 'var' instead of 'let')"
                    )));
                }
                binding.value = value;
                return Ok(());
            }
        }
        Err(EvalError::new(format!("undefined variable '{name}'")))
    }

    fn eval_block(&mut self, block: &Block) -> Result<Flow, EvalError> {
        self.push_scope();
        let res = (|| {
            let mut last = Value::Nil;
            for stmt in &block.stmts {
                match self.eval_stmt(stmt)? {
                    Flow::Normal(v) => last = v,
                    other => return Ok(other),
                }
            }
            if let Some(tail) = &block.tail_expr {
                last = self.eval_expr(tail)?;
            }
            Ok(Flow::Normal(last))
        })();
        self.pop_scope();
        res
    }

    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<Flow, EvalError> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                let val = self.eval_expr(value)?;
                self.define_let(name.clone(), val);
                Ok(Flow::Normal(Value::Nil))
            }
            Stmt::Var { name, value, .. } => {
                let val = self.eval_expr(value)?;
                self.define_var(name.clone(), val);
                Ok(Flow::Normal(Value::Nil))
            }
            Stmt::Assign { name, value } => {
                let val = self.eval_expr(value)?;
                self.set_var(name, val)?;
                Ok(Flow::Normal(Value::Nil))
            }
            Stmt::FieldAssign {
                target,
                field,
                value,
            } => {
                let target_val = self.eval_expr(target)?;
                let new_val = self.eval_expr(value)?;
                match target_val {
                    Value::Struct { fields, .. } => {
                        fields.lock().unwrap().insert(field.clone(), new_val);
                        Ok(Flow::Normal(Value::Nil))
                    }
                    other => Err(EvalError::new(format!(
                        "cannot assign field '{field}' on non-struct '{other}'"
                    ))),
                }
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
            } => {
                let target_val = self.eval_expr(target)?;
                let idx_val = self.eval_expr(index)?;
                let new_val = self.eval_expr(value)?;
                match (target_val, idx_val) {
                    (Value::Array(arr), Value::Int(i)) => {
                        let mut guard = arr.lock().unwrap();
                        if i < 0 || (i as usize) >= guard.len() {
                            return Err(EvalError::new(format!("array index {i} out of bounds")));
                        }
                        guard[i as usize] = new_val;
                        Ok(Flow::Normal(Value::Nil))
                    }
                    (a, b) => Err(EvalError::new(format!(
                        "invalid index assignment on {a} with index {b}"
                    ))),
                }
            }
            Stmt::While { cond, body } => {
                while is_truthy(&self.eval_expr(cond)?) {
                    match self.eval_block(body)? {
                        Flow::Normal(_) | Flow::Continue => {}
                        Flow::Break => break,
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                }
                Ok(Flow::Normal(Value::Nil))
            }
            Stmt::For {
                var,
                iterable,
                body,
            } => {
                let iter_val = self.eval_expr(iterable)?;
                let items: Vec<Value> = match iter_val {
                    Value::Array(arr) => arr.lock().unwrap().clone(),
                    other => {
                        return Err(EvalError::new(format!(
                            "cannot iterate over '{other}' in for loop"
                        )));
                    }
                };

                for item in items {
                    self.push_scope();
                    self.define_let(var.clone(), item);
                    let flow = self.eval_block(body);
                    self.pop_scope();
                    match flow? {
                        Flow::Normal(_) | Flow::Continue => {}
                        Flow::Break => break,
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                }
                Ok(Flow::Normal(Value::Nil))
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Return(expr_opt) => {
                let val = match expr_opt {
                    Some(e) => self.eval_expr(e)?,
                    None => Value::Nil,
                };
                Ok(Flow::Return(val))
            }
            Stmt::Expr(expr) => {
                let val = self.eval_expr(expr)?;
                Ok(Flow::Normal(val))
            }
        }
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Value, EvalError> {
        match expr {
            Expr::Int(n) => Ok(Value::Int(*n)),
            Expr::Float(n) => Ok(Value::Float(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Bool(b) => Ok(Value::Bool(*b)),
            Expr::Nil => Ok(Value::Nil),
            Expr::Ident(name) => self.get_var(name),
            Expr::Array(elems) => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.eval_expr(e)?);
                }
                Ok(Value::Array(Arc::new(Mutex::new(vals))))
            }
            Expr::StructInit { name, fields } => {
                let mut map = BTreeMap::new();
                for (k, v_expr) in fields {
                    map.insert(k.clone(), self.eval_expr(v_expr)?);
                }
                Ok(Value::Struct {
                    name: name.clone(),
                    fields: Arc::new(Mutex::new(map)),
                })
            }
            Expr::FieldAccess { target, field } => {
                let target_val = self.eval_expr(target)?;
                match target_val {
                    Value::Struct { fields, .. } => {
                        let guard = fields.lock().unwrap();
                        Ok(guard.get(field).cloned().unwrap_or(Value::Nil))
                    }
                    other => Err(EvalError::new(format!(
                        "cannot access field '{field}' on '{other}'"
                    ))),
                }
            }
            Expr::Index { target, index } => {
                let target_val = self.eval_expr(target)?;
                let idx_val = self.eval_expr(index)?;
                match (target_val, idx_val) {
                    (Value::Array(arr), Value::Int(i)) => {
                        let guard = arr.lock().unwrap();
                        if i < 0 || (i as usize) >= guard.len() {
                            return Err(EvalError::new(format!("array index {i} out of bounds")));
                        }
                        Ok(guard[i as usize].clone())
                    }
                    (Value::Str(s), Value::Int(i)) => {
                        let chars: Vec<char> = s.chars().collect();
                        if i < 0 || (i as usize) >= chars.len() {
                            return Err(EvalError::new(format!("string index {i} out of bounds")));
                        }
                        Ok(Value::Str(chars[i as usize].to_string()))
                    }
                    (a, b) => Err(EvalError::new(format!("cannot index {a} with {b}"))),
                }
            }
            Expr::EnumVariant {
                enum_name,
                variant,
                args,
            } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a)?);
                }
                Ok(Value::Enum {
                    enum_name: enum_name.clone(),
                    variant: variant.clone(),
                    args: eval_args,
                })
            }
            Expr::Range { start, end } => {
                let s = match self.eval_expr(start)? {
                    Value::Int(n) => n,
                    other => return Err(EvalError::new(format!("range start must be Int, got {other}"))),
                };
                let e = match self.eval_expr(end)? {
                    Value::Int(n) => n,
                    other => return Err(EvalError::new(format!("range end must be Int, got {other}"))),
                };
                let mut items = Vec::new();
                if s < e {
                    for i in s..e {
                        items.push(Value::Int(i));
                    }
                }
                Ok(Value::Array(Arc::new(Mutex::new(items))))
            }
            Expr::Unary { op, expr } => {
                let val = self.eval_expr(expr)?;
                match op {
                    UnaryOp::Neg => match val {
                        Value::Int(n) => Ok(Value::Int(-n)),
                        Value::Float(n) => Ok(Value::Float(-n)),
                        other => Err(EvalError::new(format!("cannot negate {other:?}"))),
                    },
                    UnaryOp::Not => Ok(Value::Bool(!is_truthy(&val))),
                }
            }
            Expr::Binary { left, op, right } => {
                if *op == BinaryOp::AndAnd {
                    let l = self.eval_expr(left)?;
                    if !is_truthy(&l) {
                        return Ok(Value::Bool(false));
                    }
                    let r = self.eval_expr(right)?;
                    return Ok(Value::Bool(is_truthy(&r)));
                }
                if *op == BinaryOp::OrOr {
                    let l = self.eval_expr(left)?;
                    if is_truthy(&l) {
                        return Ok(Value::Bool(true));
                    }
                    let r = self.eval_expr(right)?;
                    return Ok(Value::Bool(is_truthy(&r)));
                }

                let l = self.eval_expr(left)?;
                let r = self.eval_expr(right)?;
                eval_binary(&l, *op, &r)
            }
            Expr::Call { callee, args } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for a in args {
                    eval_args.push(self.eval_expr(a)?);
                }

                // Module method calls like fs.read(path), http.get(url), net.connect(host, port)
                if let Expr::FieldAccess { target, field } = callee.as_ref() {
                    let target_val = self.eval_expr(target)?;
                    return self.call_method(target_val, field, eval_args);
                }

                if let Expr::Ident(name) = callee.as_ref()
                    && let Some(val) = self.call_builtin(name, &eval_args)?
                {
                    return Ok(val);
                }

                let target = self.eval_expr(callee)?;
                match target {
                    Value::Fn(fn_name) => self.call_user_fn(&fn_name, eval_args),
                    other => Err(EvalError::new(format!("'{other}' is not callable"))),
                }
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if is_truthy(&self.eval_expr(cond)?) {
                    match self.eval_block(then_branch)? {
                        Flow::Normal(v) | Flow::Return(v) => Ok(v),
                        other => Err(EvalError::new(format!("unexpected control flow in if: {}", match other {
                            Flow::Break => "break",
                            Flow::Continue => "continue",
                            _ => "",
                        }))),
                    }
                } else if let Some(else_b) = else_branch {
                    match else_b {
                        ElseBranch::Block(b) => match self.eval_block(b)? {
                            Flow::Normal(v) | Flow::Return(v) => Ok(v),
                            _ => Ok(Value::Nil),
                        },
                        ElseBranch::If(if_expr) => self.eval_expr(if_expr),
                    }
                } else {
                    Ok(Value::Nil)
                }
            }
            Expr::Match { scrutinee, arms } => {
                let val = self.eval_expr(scrutinee)?;
                for arm in arms {
                    if let Some(bindings) = match_pattern(&arm.pattern, &val) {
                        self.push_scope();
                        for (k, v) in bindings {
                            self.define_let(k, v);
                        }
                        let res = self.eval_expr(&arm.body);
                        self.pop_scope();
                        return res;
                    }
                }
                Ok(Value::Nil)
            }
        }
    }

    fn call_builtin(&self, name: &str, args: &[Value]) -> Result<Option<Value>, EvalError> {
        match name {
            "print" => {
                let rendered: Vec<String> = args.iter().map(|v| v.to_string()).collect();
                println!("{}", rendered.join(" "));
                Ok(Some(Value::Nil))
            }
            "input" => {
                if let Some(prompt) = args.first() {
                    print!("{prompt}");
                    io::stdout().flush().map_err(|e| EvalError::new(e.to_string()))?;
                }
                let mut buf = String::new();
                io::stdin()
                    .read_line(&mut buf)
                    .map_err(|e| EvalError::new(e.to_string()))?;
                let trimmed = buf.trim_end_matches(&['\r', '\n'][..]).to_string();
                Ok(Some(Value::Str(trimmed)))
            }
            "len" => match args.first() {
                Some(Value::Str(s)) => Ok(Some(Value::Int(s.chars().count() as i64))),
                Some(Value::Array(arr)) => Ok(Some(Value::Int(arr.lock().unwrap().len() as i64))),
                Some(other) => Err(EvalError::new(format!("len() not supported for {other}"))),
                None => Err(EvalError::new("len() expects 1 argument")),
            },
            "str" => match args.first() {
                Some(v) => Ok(Some(Value::Str(v.to_string()))),
                None => Err(EvalError::new("str() expects 1 argument")),
            },
            "int" => match args.first() {
                Some(Value::Int(n)) => Ok(Some(Value::Int(*n))),
                Some(Value::Float(n)) => Ok(Some(Value::Int(*n as i64))),
                Some(Value::Bool(b)) => Ok(Some(Value::Int(if *b { 1 } else { 0 }))),
                Some(Value::Str(s)) => s
                    .trim()
                    .parse::<i64>()
                    .map(|n| Some(Value::Int(n)))
                    .map_err(|_| EvalError::new(format!("cannot convert '{s}' to Int"))),
                Some(other) => Err(EvalError::new(format!("cannot convert {other} to Int"))),
                None => Err(EvalError::new("int() expects 1 argument")),
            },
            "float" => match args.first() {
                Some(Value::Float(n)) => Ok(Some(Value::Float(*n))),
                Some(Value::Int(n)) => Ok(Some(Value::Float(*n as f64))),
                Some(Value::Str(s)) => s
                    .trim()
                    .parse::<f64>()
                    .map(|n| Some(Value::Float(n)))
                    .map_err(|_| EvalError::new(format!("cannot convert '{s}' to Float"))),
                Some(other) => Err(EvalError::new(format!("cannot convert {other} to Float"))),
                None => Err(EvalError::new("float() expects 1 argument")),
            },
            "push" => match (args.first(), args.get(1)) {
                (Some(Value::Array(arr)), Some(val)) => {
                    arr.lock().unwrap().push(val.clone());
                    Ok(Some(Value::Nil))
                }
                _ => Err(EvalError::new("push(array, value) expects 2 arguments")),
            },
            "split" => match (args.first(), args.get(1)) {
                (Some(Value::Str(s)), Some(Value::Str(sep))) => {
                    let parts: Vec<Value> = s.split(sep.as_str()).map(|p| Value::Str(p.to_string())).collect();
                    Ok(Some(Value::Array(Arc::new(Mutex::new(parts)))))
                }
                _ => Err(EvalError::new("split(str, sep) expects 2 strings")),
            },
            "trim" => match args.first() {
                Some(Value::Str(s)) => Ok(Some(Value::Str(s.trim().to_string()))),
                _ => Err(EvalError::new("trim(str) expects 1 string")),
            },
            "contains" => match (args.first(), args.get(1)) {
                (Some(Value::Str(s)), Some(Value::Str(sub))) => {
                    Ok(Some(Value::Bool(s.contains(sub.as_str()))))
                }
                _ => Err(EvalError::new("contains(str, sub) expects 2 strings")),
            },
            "replace" => match (args.first(), args.get(1), args.get(2)) {
                (Some(Value::Str(s)), Some(Value::Str(from)), Some(Value::Str(to))) => {
                    Ok(Some(Value::Str(s.replace(from.as_str(), to.as_str()))))
                }
                _ => Err(EvalError::new("replace(str, old, new) expects 3 strings")),
            },
            _ => Ok(None),
        }
    }

    fn call_method(&self, target: Value, method: &str, args: Vec<Value>) -> Result<Value, EvalError> {
        match target {
            Value::Module(mod_name) => match mod_name.as_str() {
                "fs" => match method {
                    "read" => {
                        let path = expect_str(&args, 0, "fs.read(path)")?;
                        fs::read_to_string(&path)
                            .map(Value::Str)
                            .map_err(|e| EvalError::new(format!("fs.read error: {e}")))
                    }
                    "write" => {
                        let path = expect_str(&args, 0, "fs.write(path, data)")?;
                        let data = expect_str(&args, 1, "fs.write(path, data)")?;
                        fs::write(&path, data)
                            .map(|_| Value::Bool(true))
                            .map_err(|e| EvalError::new(format!("fs.write error: {e}")))
                    }
                    "append" => {
                        let path = expect_str(&args, 0, "fs.append(path, data)")?;
                        let data = expect_str(&args, 1, "fs.append(path, data)")?;
                        let mut file = fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&path)
                            .map_err(|e| EvalError::new(format!("fs.append error: {e}")))?;
                        file.write_all(data.as_bytes())
                            .map(|_| Value::Bool(true))
                            .map_err(|e| EvalError::new(format!("fs.append error: {e}")))
                    }
                    "exists" => {
                        let path = expect_str(&args, 0, "fs.exists(path)")?;
                        Ok(Value::Bool(std::path::Path::new(&path).exists()))
                    }
                    _ => Err(EvalError::new(format!("unknown fs method '{method}'"))),
                },
                "env" => match method {
                    "get" => {
                        let key = expect_str(&args, 0, "env.get(key)")?;
                        match std::env::var(&key) {
                            Ok(v) => Ok(Value::Str(v)),
                            Err(_) => Ok(Value::Nil),
                        }
                    }
                    "set" => {
                        let key = expect_str(&args, 0, "env.set(key, val)")?;
                        let val = expect_str(&args, 1, "env.set(key, val)")?;
                        unsafe {
                            std::env::set_var(&key, &val);
                        }
                        Ok(Value::Bool(true))
                    }
                    _ => Err(EvalError::new(format!("unknown env method '{method}'"))),
                },
                "json" => match method {
                    "stringify" => {
                        let val = args
                            .first()
                            .ok_or_else(|| EvalError::new("json.stringify(val) expects 1 arg"))?;
                        Ok(Value::Str(value_to_json(val)))
                    }
                    "parse" => {
                        let raw = expect_str(&args, 0, "json.parse(str)")?;
                        parse_simple_json(raw.trim())
                    }
                    _ => Err(EvalError::new(format!("unknown json method '{method}'"))),
                },
                "http" => match method {
                    "get" => {
                        let url = expect_str(&args, 0, "http.get(url)")?;
                        http_request("GET", &url, None)
                    }
                    "post" => {
                        let url = expect_str(&args, 0, "http.post(url, body)")?;
                        let body = args.get(1).map(|v| v.to_string()).unwrap_or_default();
                        http_request("POST", &url, Some(&body))
                    }
                    _ => Err(EvalError::new(format!("unknown http method '{method}'"))),
                },
                "net" => match method {
                    "connect" => {
                        let host = expect_str(&args, 0, "net.connect(host, port)")?;
                        let port = expect_int(&args, 1, "net.connect(host, port)")? as u16;
                        let stream = TcpStream::connect((host.as_str(), port))
                            .map_err(|e| EvalError::new(format!("net.connect failed: {e}")))?;
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                        Ok(Value::TcpStream(Arc::new(Mutex::new(Some(stream)))))
                    }
                    "listen" => {
                        let host = expect_str(&args, 0, "net.listen(host, port)")?;
                        let port = expect_int(&args, 1, "net.listen(host, port)")? as u16;
                        let listener = TcpListener::bind((host.as_str(), port))
                            .map_err(|e| EvalError::new(format!("net.listen failed: {e}")))?;
                        Ok(Value::TcpListener(Arc::new(Mutex::new(listener))))
                    }
                    _ => Err(EvalError::new(format!("unknown net method '{method}'"))),
                },
                _ => Err(EvalError::new(format!("unknown module '{mod_name}'"))),
            },
            Value::TcpListener(listener_arc) => match method {
                "accept" => {
                    let listener = listener_arc.lock().unwrap();
                    let (stream, _addr) = listener
                        .accept()
                        .map_err(|e| EvalError::new(format!("accept failed: {e}")))?;
                    Ok(Value::TcpStream(Arc::new(Mutex::new(Some(stream)))))
                }
                _ => Err(EvalError::new(format!("unknown listener method '{method}'"))),
            },
            Value::TcpStream(stream_arc) => match method {
                "read_line" => {
                    let mut guard = stream_arc.lock().unwrap();
                    let stream = guard
                        .as_mut()
                        .ok_or_else(|| EvalError::new("socket is closed"))?;
                    let cloned = stream
                        .try_clone()
                        .map_err(|e| EvalError::new(format!("socket clone failed: {e}")))?;
                    let mut reader = BufReader::new(cloned);
                    let mut line = String::new();
                    reader
                        .read_line(&mut line)
                        .map_err(|e| EvalError::new(format!("read_line failed: {e}")))?;
                    Ok(Value::Str(line.trim_end_matches(&['\r', '\n'][..]).to_string()))
                }
                "read" => {
                    let mut guard = stream_arc.lock().unwrap();
                    let stream = guard
                        .as_mut()
                        .ok_or_else(|| EvalError::new("socket is closed"))?;
                    let mut buf = String::new();
                    stream
                        .read_to_string(&mut buf)
                        .map_err(|e| EvalError::new(format!("read failed: {e}")))?;
                    Ok(Value::Str(buf))
                }
                "write" => {
                    let data = expect_str(&args, 0, "conn.write(data)")?;
                    let mut guard = stream_arc.lock().unwrap();
                    let stream = guard
                        .as_mut()
                        .ok_or_else(|| EvalError::new("socket is closed"))?;
                    let written = stream
                        .write(data.as_bytes())
                        .map_err(|e| EvalError::new(format!("write failed: {e}")))?;
                    let _ = stream.flush();
                    Ok(Value::Int(written as i64))
                }
                "close" => {
                    let mut guard = stream_arc.lock().unwrap();
                    if let Some(s) = guard.take() {
                        let _ = s.shutdown(std::net::Shutdown::Both);
                    }
                    Ok(Value::Nil)
                }
                _ => Err(EvalError::new(format!("unknown stream method '{method}'"))),
            },
            other => Err(EvalError::new(format!(
                "cannot call method '{method}' on '{other}'"
            ))),
        }
    }

    fn call_user_fn(&mut self, name: &str, args: Vec<Value>) -> Result<Value, EvalError> {
        let fn_decl = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| EvalError::new(format!("unknown function '{name}'")))?;

        if args.len() != fn_decl.params.len() {
            return Err(EvalError::new(format!(
                "function '{name}' expects {} arguments, got {}",
                fn_decl.params.len(),
                args.len()
            )));
        }

        let global_scope = self.scopes.first().cloned().unwrap_or_default();
        let saved_scopes = std::mem::take(&mut self.scopes);

        let mut fn_scope = HashMap::new();
        for (param, arg_val) in fn_decl.params.iter().zip(args.into_iter()) {
            fn_scope.insert(
                param.name.clone(),
                Binding {
                    value: arg_val,
                    mutable: false,
                },
            );
        }

        self.scopes = vec![global_scope, fn_scope];
        let result = self.eval_block(&fn_decl.body);
        self.scopes = saved_scopes;

        match result? {
            Flow::Normal(v) | Flow::Return(v) => Ok(v),
            _ => Ok(Value::Nil),
        }
    }
}

impl Default for Evaluator {
    fn default() -> Self {
        Self::new()
    }
}

fn expect_str(args: &[Value], idx: usize, sig: &str) -> Result<String, EvalError> {
    match args.get(idx) {
        Some(Value::Str(s)) => Ok(s.clone()),
        _ => Err(EvalError::new(format!("{sig} expects string at arg {}", idx + 1))),
    }
}

fn expect_int(args: &[Value], idx: usize, sig: &str) -> Result<i64, EvalError> {
    match args.get(idx) {
        Some(Value::Int(n)) => Ok(*n),
        _ => Err(EvalError::new(format!("{sig} expects Int at arg {}", idx + 1))),
    }
}

fn match_pattern(pat: &Pattern, val: &Value) -> Option<Vec<(String, Value)>> {
    match pat {
        Pattern::Wildcard => Some(vec![]),
        Pattern::Ident(name) => Some(vec![(name.clone(), val.clone())]),
        Pattern::Int(n) => matches!(val, Value::Int(v) if v == n).then_some(vec![]),
        Pattern::Str(s) => matches!(val, Value::Str(v) if v == s).then_some(vec![]),
        Pattern::Bool(b) => matches!(val, Value::Bool(v) if v == b).then_some(vec![]),
        Pattern::EnumVariant {
            enum_name,
            variant,
            bindings,
        } => match val {
            Value::Enum {
                enum_name: ve,
                variant: vv,
                args,
            } if ve == enum_name && vv == variant && bindings.len() == args.len() => {
                Some(
                    bindings
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect(),
                )
            }
            _ => None,
        },
    }
}

fn value_to_json(val: &Value) -> String {
    match val {
        Value::Int(n) => n.to_string(),
        Value::Float(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Nil => "null".to_string(),
        Value::Str(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Value::Array(arr) => {
            let guard = arr.lock().unwrap();
            let items: Vec<String> = guard.iter().map(value_to_json).collect();
            format!("[{}]", items.join(","))
        }
        Value::Struct { fields, .. } => {
            let guard = fields.lock().unwrap();
            let entries: Vec<String> = guard
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", k, value_to_json(v)))
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        other => format!("\"{}\"", other.to_string().replace('"', "\\\"")),
    }
}

fn parse_simple_json(s: &str) -> Result<Value, EvalError> {
    if s == "null" {
        return Ok(Value::Nil);
    }
    if s == "true" {
        return Ok(Value::Bool(true));
    }
    if s == "false" {
        return Ok(Value::Bool(false));
    }
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        return Ok(Value::Str(s[1..s.len() - 1].to_string()));
    }
    if let Ok(n) = s.parse::<i64>() {
        return Ok(Value::Int(n));
    }
    if let Ok(f) = s.parse::<f64>() {
        return Ok(Value::Float(f));
    }
    if s.starts_with('{') && s.ends_with('}') {
        let mut map = BTreeMap::new();
        let inner = s[1..s.len() - 1].trim();
        if !inner.is_empty() {
            for pair in inner.split(',') {
                let Some((k_raw, v_raw)) = pair.split_once(':') else {
                    return Err(EvalError::new("invalid JSON object entry"));
                };
                let key = k_raw.trim().trim_matches('"').to_string();
                let val = parse_simple_json(v_raw.trim())?;
                map.insert(key, val);
            }
        }
        return Ok(Value::Struct {
            name: "JsonObject".to_string(),
            fields: Arc::new(Mutex::new(map)),
        });
    }
    if s.starts_with('[') && s.ends_with(']') {
        let mut items = Vec::new();
        let inner = s[1..s.len() - 1].trim();
        if !inner.is_empty() {
            for item in inner.split(',') {
                items.push(parse_simple_json(item.trim())?);
            }
        }
        return Ok(Value::Array(Arc::new(Mutex::new(items))));
    }
    Err(EvalError::new(format!("unsupported JSON fragment: {s}")))
}

fn http_request(method: &str, url: &str, body: Option<&str>) -> Result<Value, EvalError> {
    let call_result = match method {
        "GET" => ureq::get(url).call(),
        "POST" => {
            let payload = body.unwrap_or("");
            ureq::post(url).send(payload)
        }
        other => return Err(EvalError::new(format!("unsupported HTTP method '{other}'"))),
    };

    match call_result {
        Ok(mut resp) => {
            let status = resp.status().as_u16() as i64;
            let ok = (200..300).contains(&status);
            let text = resp
                .body_mut()
                .read_to_string()
                .map_err(|e| EvalError::new(format!("HTTP read body failed: {e}")))?;

            let mut fields = BTreeMap::new();
            fields.insert("ok".to_string(), Value::Bool(ok));
            fields.insert("status".to_string(), Value::Int(status));
            fields.insert("body".to_string(), Value::Str(text));

            Ok(Value::Struct {
                name: "HttpResponse".to_string(),
                fields: Arc::new(Mutex::new(fields)),
            })
        }
        Err(ureq::Error::StatusCode(code)) => {
            let status = code as i64;
            let mut fields = BTreeMap::new();
            fields.insert("ok".to_string(), Value::Bool(false));
            fields.insert("status".to_string(), Value::Int(status));
            fields.insert("body".to_string(), Value::Str(String::new()));

            Ok(Value::Struct {
                name: "HttpResponse".to_string(),
                fields: Arc::new(Mutex::new(fields)),
            })
        }
        Err(e) => Err(EvalError::new(format!("HTTP request failed: {e}"))),
    }
}

fn is_truthy(val: &Value) -> bool {
    match val {
        Value::Bool(b) => *b,
        Value::Nil => false,
        Value::Int(n) => *n != 0,
        Value::Float(n) => *n != 0.0,
        Value::Str(s) => !s.is_empty(),
        Value::Array(a) => !a.lock().unwrap().is_empty(),
        _ => true,
    }
}

fn eval_binary(l: &Value, op: BinaryOp, r: &Value) -> Result<Value, EvalError> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => match op {
            BinaryOp::Add => Ok(Value::Int(a + b)),
            BinaryOp::Sub => Ok(Value::Int(a - b)),
            BinaryOp::Mul => Ok(Value::Int(a * b)),
            BinaryOp::Div => {
                if *b == 0 {
                    Err(EvalError::new("division by zero"))
                } else {
                    Ok(Value::Int(a / b))
                }
            }
            BinaryOp::Mod => {
                if *b == 0 {
                    Err(EvalError::new("modulo by zero"))
                } else {
                    Ok(Value::Int(a % b))
                }
            }
            BinaryOp::EqEq => Ok(Value::Bool(a == b)),
            BinaryOp::BangEq => Ok(Value::Bool(a != b)),
            BinaryOp::Lt => Ok(Value::Bool(a < b)),
            BinaryOp::LtEq => Ok(Value::Bool(a <= b)),
            BinaryOp::Gt => Ok(Value::Bool(a > b)),
            BinaryOp::GtEq => Ok(Value::Bool(a >= b)),
            BinaryOp::AndAnd | BinaryOp::OrOr => unreachable!(),
        },
        (Value::Float(a), Value::Float(b)) => match op {
            BinaryOp::Add => Ok(Value::Float(a + b)),
            BinaryOp::Sub => Ok(Value::Float(a - b)),
            BinaryOp::Mul => Ok(Value::Float(a * b)),
            BinaryOp::Div => Ok(Value::Float(a / b)),
            BinaryOp::Mod => Ok(Value::Float(a % b)),
            BinaryOp::EqEq => Ok(Value::Bool(a == b)),
            BinaryOp::BangEq => Ok(Value::Bool(a != b)),
            BinaryOp::Lt => Ok(Value::Bool(a < b)),
            BinaryOp::LtEq => Ok(Value::Bool(a <= b)),
            BinaryOp::Gt => Ok(Value::Bool(a > b)),
            BinaryOp::GtEq => Ok(Value::Bool(a >= b)),
            BinaryOp::AndAnd | BinaryOp::OrOr => unreachable!(),
        },
        (Value::Str(a), Value::Str(b)) => match op {
            BinaryOp::Add => Ok(Value::Str(format!("{a}{b}"))),
            BinaryOp::EqEq => Ok(Value::Bool(a == b)),
            BinaryOp::BangEq => Ok(Value::Bool(a != b)),
            _ => Err(EvalError::new(format!("unsupported string operator {op:?}"))),
        },
        (Value::Bool(a), Value::Bool(b)) => match op {
            BinaryOp::EqEq => Ok(Value::Bool(a == b)),
            BinaryOp::BangEq => Ok(Value::Bool(a != b)),
            _ => Err(EvalError::new(format!("unsupported bool operator {op:?}"))),
        },
        _ => match op {
            BinaryOp::EqEq => Ok(Value::Bool(l == r)),
            BinaryOp::BangEq => Ok(Value::Bool(l != r)),
            _ => Err(EvalError::new(format!(
                "type mismatch for {op:?}: {l:?} and {r:?}"
            ))),
        },
    }
}