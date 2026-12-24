use crate::clorure::analyzer::AnalyzerError;
use crate::clorure::backend::bytecode::VmError;
use crate::clorure::forms::Symbol;
use crate::clorure::macro_support::MacroError;
use crate::clorure::reader::ReaderError;

/// Error returned by every fallible entrypoint of the crate, tagged by the pipeline stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClorureError {
    Reader(ReaderError),
    Analyzer(AnalyzerError),
    Macro(MacroError),
    Vm(Box<VmError>),
    Load(LoadError),
}

impl ClorureError {
    /// Creates the runtime error that native functions and host adapters return.
    pub fn runtime(message: impl Into<String>) -> Self {
        Self::Vm(Box::new(VmError::runtime(message)))
    }

    /// Returns the VM error when evaluation failed at runtime.
    pub fn as_vm(&self) -> Option<&VmError> {
        match self {
            Self::Vm(error) => Some(error),
            _ => None,
        }
    }
}

impl std::fmt::Display for ClorureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reader(error) => error.fmt(f),
            Self::Analyzer(error) => error.fmt(f),
            Self::Macro(error) => error.fmt(f),
            Self::Vm(error) => error.fmt(f),
            Self::Load(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ClorureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Reader(error) => Some(error),
            Self::Analyzer(error) => Some(error),
            Self::Macro(error) => Some(error),
            Self::Vm(error) => Some(error.as_ref()),
            Self::Load(error) => Some(error),
        }
    }
}

impl From<ReaderError> for ClorureError {
    fn from(error: ReaderError) -> Self {
        Self::Reader(error)
    }
}

impl From<AnalyzerError> for ClorureError {
    fn from(error: AnalyzerError) -> Self {
        match error.macro_error {
            Some(macro_error) => Self::Macro(*macro_error),
            None => Self::Analyzer(error),
        }
    }
}

impl From<MacroError> for ClorureError {
    fn from(error: MacroError) -> Self {
        Self::Macro(error)
    }
}

impl From<VmError> for ClorureError {
    fn from(error: VmError) -> Self {
        Self::Vm(Box::new(error))
    }
}

impl From<LoadError> for ClorureError {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadErrorKind {
    InvalidName,
    NotFound,
    CircularRequire,
    Io,
}

/// Failure to resolve or read a namespace or source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError {
    pub kind: LoadErrorKind,
    /// The namespace name or file path that was requested.
    pub target: String,
    pub message: String,
}

impl LoadError {
    pub fn new(kind: LoadErrorKind, target: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind,
            target: target.into(),
            message: message.into(),
        }
    }

    pub(crate) fn invalid_name(ns: &Symbol) -> Self {
        Self::new(
            LoadErrorKind::InvalidName,
            ns.to_string(),
            format!("invalid namespace name '{ns}'"),
        )
    }

    pub(crate) fn circular(ns: &Symbol) -> Self {
        Self::new(
            LoadErrorKind::CircularRequire,
            ns.to_string(),
            format!("circular namespace require detected for '{ns}'"),
        )
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LoadError {}
