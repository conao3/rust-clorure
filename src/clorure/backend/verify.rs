use crate::clorure::backend::bytecode::{BytecodeProgram, Instruction};

/// Violation of the structural rules that [`verify_bytecode`] checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    /// Index of the offending instruction.
    pub ip: usize,
    pub message: String,
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid bytecode at instruction {}: {}",
            self.ip, self.message
        )
    }
}

impl std::error::Error for VerifyError {}

/// Abstract machine state on entry to an instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    stack: usize,
    /// Resume target, stack depth, and pending depth of each installed handler.
    handlers: Vec<(usize, usize, usize)>,
    pending: usize,
}

/// Checks a program and its nested closures without running them.
///
/// In a verified program every reachable jump lands inside the program, the operand stack never
/// underflows, every path reaches an instruction with the same stack, handler, and pending-error
/// depth, and `Return` leaves exactly one value.
pub fn verify_bytecode(program: &BytecodeProgram) -> Result<(), VerifyError> {
    let instructions = &program.instructions;
    if instructions.len() != program.source_map.len() {
        return Err(VerifyError {
            ip: 0,
            message: format!(
                "source map has {} entries for {} instructions",
                program.source_map.len(),
                instructions.len()
            ),
        });
    }
    for instruction in instructions {
        if let Instruction::MakeClosure { methods, .. } = instruction {
            for method in methods.iter() {
                verify_bytecode(&method.body)?;
            }
        }
    }

    let mut states: Vec<Option<State>> = vec![None; instructions.len()];
    let mut worklist = vec![(
        0,
        0,
        State {
            stack: 0,
            handlers: Vec::new(),
            pending: 0,
        },
    )];
    while let Some((from, ip, state)) = worklist.pop() {
        let Some(slot) = states.get_mut(ip) else {
            return Err(VerifyError {
                ip: from,
                message: format!("control reaches {ip}, outside the program"),
            });
        };
        match slot {
            Some(known) if *known == state => continue,
            Some(known) => {
                return Err(VerifyError {
                    ip,
                    message: format!("paths disagree on entry: {known:?} and {state:?}"),
                });
            }
            None => *slot = Some(state.clone()),
        }
        for (target, next) in successors(&instructions[ip], ip, state)
            .map_err(|message| VerifyError { ip, message })?
        {
            worklist.push((ip, target, next));
        }
    }
    Ok(())
}

fn successors(
    instruction: &Instruction,
    ip: usize,
    mut state: State,
) -> Result<Vec<(usize, State)>, String> {
    let next = ip + 1;
    let (pops, pushes) = match instruction {
        Instruction::Const(_)
        | Instruction::LookupVar(_)
        | Instruction::LookupLocal(_)
        | Instruction::MakeClosure { .. } => (0, 1),
        Instruction::SetLocal(_) | Instruction::SetGlobal(_) => (1, 1),
        Instruction::MakeVector(count) => (*count, 1),
        Instruction::MakeMap(count) => (count.saturating_mul(2), 1),
        Instruction::Call(argc) | Instruction::TailCall(argc) => (argc.saturating_add(1), 1),
        Instruction::BranchNil(_) | Instruction::Pop | Instruction::Throw | Instruction::Return => {
            (1, 0)
        }
        Instruction::RecurTo { bindings, .. } => (bindings.len(), 0),
        Instruction::Jump(_)
        | Instruction::PushHandler(_)
        | Instruction::PushFinally(_)
        | Instruction::PopHandler
        | Instruction::EnterFinally
        | Instruction::EndFinally => (0, 0),
    };
    state.stack = state
        .stack
        .checked_sub(pops)
        .ok_or_else(|| format!("needs {pops} operand(s), found {}", state.stack))?
        + pushes;

    Ok(match instruction {
        Instruction::Jump(target) | Instruction::RecurTo { target, .. } => vec![(*target, state)],
        Instruction::BranchNil(target) => vec![(*target, state.clone()), (next, state)],
        Instruction::Throw => Vec::new(),
        Instruction::Return => {
            if state.stack != 0 || !state.handlers.is_empty() || state.pending != 0 {
                return Err(format!("returns with unfinished state {state:?}"));
            }
            Vec::new()
        }
        Instruction::TailCall(_) => {
            if state.stack != 1 || !state.handlers.is_empty() || state.pending != 0 {
                return Err(format!("tail call with unfinished state {state:?}"));
            }
            vec![(next, state)]
        }
        Instruction::PushHandler(target) | Instruction::PushFinally(target) => {
            let mut resumed = state.clone();
            if matches!(instruction, Instruction::PushHandler(_)) {
                resumed.stack += 1;
            } else {
                resumed.pending += 1;
            }
            state.handlers.push((*target, state.stack, state.pending));
            vec![(*target, resumed), (next, state)]
        }
        Instruction::PopHandler => {
            state
                .handlers
                .pop()
                .ok_or("removes a handler that is not installed")?;
            vec![(next, state)]
        }
        Instruction::EnterFinally => {
            state.pending += 1;
            vec![(next, state)]
        }
        Instruction::EndFinally => {
            state.pending = state
                .pending
                .checked_sub(1)
                .ok_or("ends a finally body that was not entered")?;
            vec![(next, state)]
        }
        _ => vec![(next, state)],
    })
}
