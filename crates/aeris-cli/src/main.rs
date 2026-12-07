use aeris_eval::{Evaluator, Value};
use aeris_lexer::Lexer;
use aeris_parser::parse;
use aether::{Severity, analyze};
use std::env;
use std::fs;

pub const AERIS_ICON_SVG: &str = include_str!("../../../assets/aeris-icon.svg");

fn main() {
    let sample = r#"
fn fib(n: Int) -> Int {
    if n <= 1 {
        n
    } else {
        fib(n - 1) + fib(n - 2)
    }
}

let result = fib(8)
print("fib(8) =", result)
result
"#;

    let args: Vec<String> = env::args().skip(1).collect();
    let (mode, file_path) = match args.as_slice() {
        [] => ("run", None),
        [cmd] if matches!(cmd.as_str(), "run" | "ast" | "tokens" | "aether") => {
            (cmd.as_str(), None)
        }
        [cmd, path] if matches!(cmd.as_str(), "run" | "ast" | "tokens" | "aether") => {
            (cmd.as_str(), Some(path.as_str()))
        }
        [path] => ("run", Some(path.as_str())),
        _ => {
            eprintln!("usage: aeris [run|ast|tokens|aether] [path.ae]");
            std::process::exit(1);
        }
    };

    let source = match file_path {
        Some(path) => fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("failed to read '{path}': {e}");
            std::process::exit(1);
        }),
        None => sample.to_string(),
    };

    match mode {
        "tokens" => {
            let mut lexer = Lexer::new(&source);
            for token in lexer.tokenize() {
                println!(
                    "{:>3}:{:<3} {:?} ({:?})",
                    token.line, token.column, token.kind, token.lexeme
                );
            }
        }
        "ast" => match parse(&source) {
            Ok(program) => println!("{program:#?}"),
            Err(err) => {
                eprintln!("parse error at {}:{}: {}", err.line, err.column, err.message);
                std::process::exit(1);
            }
        },
        "aether" => {
            let report = analyze(&source);
            println!("tokens: {}", report.token_count);
            println!("functions: {:?}", report.functions);
            if report.diagnostics.is_empty() {
                println!("diagnostics: none");
            } else {
                for diag in &report.diagnostics {
                    let sev = match diag.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                    };
                    println!("{}:{} [{}] {}", diag.line, diag.column, sev, diag.message);
                }
            }
        }
        "run" => {
            let program = match parse(&source) {
                Ok(prog) => prog,
                Err(err) => {
                    eprintln!("parse error at {}:{}: {}", err.line, err.column, err.message);
                    std::process::exit(1);
                }
            };

            let mut evaluator = Evaluator::new();
            match evaluator.eval_program(&program) {
                Ok(Value::Nil) => {}
                Ok(val) => println!("{val}"),
                Err(err) => {
                    eprintln!("runtime error: {}", err.message);
                    std::process::exit(1);
                }
            }
        }
        _ => unreachable!(),
    }
}