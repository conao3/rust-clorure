#![doc = include_str!("../README.md")]

mod clorure;

pub use clorure::{
    analyzer, aot, ast, backend, bootstrap, compiler, core, env, error, forms, interop,
    macro_support, reader, repl, runtime, session,
};

pub use clorure::analyzer::AnalyzerError;
pub use clorure::backend::bytecode::{Vm, VmError, VmErrorKind, VmLimits};
pub use clorure::env::{AnalysisEnv, CompilerWarning};
pub use clorure::error::{ClorureError, LoadError, LoadErrorKind};
pub use clorure::forms::{Form, FormKind, Keyword, ReaderMeta, Symbol};
pub use clorure::interop::rust::{Capability, HostAdapter};
pub use clorure::macro_support::MacroError;
pub use clorure::reader::{Reader, ReaderError, ReaderOptions};
pub use clorure::runtime::value::{FnValue, NativeFn, Value};
pub use clorure::session::{
    AnalysisOutcome, EvalOutcome, Evaluator, FileSystemLoader, Loader, Session, VmEvaluator,
};
