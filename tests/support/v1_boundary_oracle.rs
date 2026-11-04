//! Independent reduced wait protocol. No abstract domains, verifier effects or
//! transition functions are used. Concrete cycles are deliberately bounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Pending,
    Success,
    Error,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latch {
    Pending,
    Success,
    Error,
    Deadline,
}
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    pub cycle: u64,
    pub remaining: u64,
    pub response: Response,
    pub latched: Latch,
    pub suspended: bool,
    pub consumed: bool,
}
pub fn wait(
    budget: u64,
    response_at: u64,
    error: bool,
    interrupt_at: Option<u64>,
) -> Vec<Observation> {
    let mut response = if response_at == 0 {
        if error {
            Response::Error
        } else {
            Response::Success
        }
    } else {
        Response::Pending
    };
    let mut latched = Latch::Pending;
    let mut remaining = budget;
    let mut out = vec![];
    for cycle in 1..=budget {
        // Fixed publication/time -> external -> latch -> interrupt -> publish.
        remaining -= 1;
        if cycle == response_at {
            response = if error {
                Response::Error
            } else {
                Response::Success
            };
        }
        if remaining == 0 {
            latched = match response {
                Response::Pending => Latch::Deadline,
                Response::Success => Latch::Success,
                Response::Error => Latch::Error,
            };
        }
        let suspended =
            interrupt_at == Some(cycle) || matches!(latched, Latch::Error | Latch::Deadline);
        let consumed = !suspended && latched == Latch::Success;
        out.push(Observation {
            cycle,
            remaining,
            response,
            latched,
            suspended,
            consumed,
        });
        if suspended || consumed {
            break;
        }
    }
    out
}

/// Literal bounded recovery protocol. The return fetch completes one cycle
/// after eret; it supplies the minimum retry cycle rather than restarting W.
pub fn resumed_wait(budget: u64, response_at: u64, error: bool, eret_at: u64) -> (u64, Latch) {
    let mut latched = Latch::Pending;
    for cycle in 1..=budget.max(eret_at + 1) {
        if cycle == budget {
            latched = if response_at > cycle {
                Latch::Deadline
            } else if error {
                Latch::Error
            } else {
                Latch::Success
            };
        }
        if cycle > eret_at && latched != Latch::Pending {
            return (cycle, latched);
        }
    }
    unreachable!("bounded response/return must reach a publication or fault")
}
