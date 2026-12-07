use aether::{Severity, analyze};
use std::env;
use std::fs;
use std::process;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let path = match args.as_slice() {
        [p] if p != "-h" && p != "--help" => p.as_str(),
        _ => {
            eprintln!("usage: aether <path.ae>");
            process::exit(1);
        }
    };

    let source = fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("failed to read '{path}': {e}");
        process::exit(1);
    });

    let report = analyze(&source);
    println!("tokens: {}", report.token_count);
    println!("functions: {:?}", report.functions);

    let mut has_error = false;
    if report.diagnostics.is_empty() {
        println!("diagnostics: none");
    } else {
        for diag in &report.diagnostics {
            let sev = match diag.severity {
                Severity::Error => {
                    has_error = true;
                    "error"
                }
                Severity::Warning => "warning",
            };
            println!("{}:{} [{}] {}", diag.line, diag.column, sev, diag.message);
        }
    }

    if has_error {
        process::exit(1);
    }
}