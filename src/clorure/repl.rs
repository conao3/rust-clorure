use crate::clorure::env::AnalysisEnv;
use crate::clorure::error::ClorureError;
use crate::clorure::session::{AnalysisOutcome, EvalOutcome, Session};

pub fn eval_str(
    session: &mut Session,
    source: &str,
    env: AnalysisEnv,
) -> Result<EvalOutcome, ClorureError> {
    session.eval_str(source, env)
}

pub fn analyze_str(
    session: &mut Session,
    source: &str,
    env: AnalysisEnv,
) -> Result<AnalysisOutcome, ClorureError> {
    session.analyze_str(source, env)
}
