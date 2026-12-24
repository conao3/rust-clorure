//! Evaluates the source given as arguments, or read from standard input, and prints the result.
//!
//! ```sh
//! cargo run --example eval -- '(+ 1 2)'
//! echo '(+ 1 2)' | cargo run --example eval
//! ```

use std::io::Read;
use std::process::ExitCode;

use clorure::{AnalysisEnv, Session, Value};

fn read_source() -> std::io::Result<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return Ok(args.join(" "));
    }
    let mut source = String::new();
    std::io::stdin().read_to_string(&mut source)?;
    Ok(source)
}

fn main() -> ExitCode {
    let source = match read_source() {
        Ok(source) => source,
        Err(error) => {
            eprintln!("cannot read standard input: {error}");
            return ExitCode::FAILURE;
        }
    };
    match Session::default().eval_str(&source, AnalysisEnv::default()) {
        Ok(outcome) => {
            println!("{}", outcome.return_value.unwrap_or(Value::Nil));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
