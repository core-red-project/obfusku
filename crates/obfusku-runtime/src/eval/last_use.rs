//! Turns the last copy out of a register into a move, so a collection that
//! flows through a call stays unshared and is updated in place.

use super::code::{Op, Proto, Source};

/// Backward liveness. A loop jumps back, so passes repeat until none finds a
/// register newly read.
pub(super) fn take_dead_moves(proto: &mut Proto) {
    // A raise can leave from anywhere under a handler, so whatever the handler
    // reads stays live all the way to it.
    let handlers: Vec<(usize, usize)> = proto
        .code
        .iter()
        .enumerate()
        .filter_map(|(pc, op)| match op {
            Op::Handler { to, .. } => Some((pc, *to as usize)),
            _ => None,
        })
        .collect();
    let words = proto.registers.div_ceil(64) as usize;
    let mut live_in = vec![vec![0u64; words]; proto.code.len()];
    let mut live_out = live_in.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for pc in (0..proto.code.len()).rev() {
            let op = proto.code[pc];
            let (falls, jump) = successors(op);
            let mut live = vec![0u64; words];
            for next in falls.then_some(pc + 1).into_iter().chain(jump) {
                if let Some(after) = live_in.get(next) {
                    live.iter_mut().zip(after).for_each(|(l, a)| *l |= a);
                }
            }
            live_out[pc].clone_from(&live);
            if let Some(dst) = written(op) {
                live[dst as usize / 64] &= !(1 << (dst % 64));
            }
            reads(proto, op, |r| live[r as usize / 64] |= 1 << (r % 64));
            for &(_, to) in handlers.iter().filter(|(from, to)| *from < pc && pc < *to) {
                for ((before, after), handled) in
                    live.iter_mut().zip(&mut live_out[pc]).zip(&live_in[to])
                {
                    *before |= handled;
                    *after |= handled;
                }
            }
            if live != live_in[pc] {
                live_in[pc] = live;
                changed = true;
            }
        }
    }
    for (op, live) in proto.code.iter_mut().zip(live_out) {
        if let Op::Move { dst, src } = *op
            && live[src as usize / 64] & (1 << (src % 64)) == 0
        {
            *op = Op::Take { dst, src };
        }
    }
}

/// Whether control can reach the next instruction, and where else it goes.
fn successors(op: Op) -> (bool, Option<usize>) {
    match op {
        Op::Jump { to } => (false, Some(to as usize)),
        Op::Unless { to, .. }
        | Op::UnlessCmp { to, .. }
        | Op::UnlessCmpInt { to, .. }
        | Op::UnlessCon { to, .. }
        | Op::UnlessLit { to, .. }
        | Op::Handler { to, .. } => (true, Some(to as usize)),
        Op::Return { .. }
        | Op::TailCall { .. }
        | Op::TailGlobal { .. }
        | Op::TailSibling { .. }
        | Op::Raise { .. }
        | Op::NoMatch => (false, None),
        _ => (true, None),
    }
}

/// The register `op` overwrites whenever it completes. One left out here only
/// costs a copy.
fn written(op: Op) -> Option<u32> {
    match op {
        Op::Move { dst, .. }
        | Op::Take { dst, .. }
        | Op::Int { dst, .. }
        | Op::Const { dst, .. }
        | Op::Captured { dst, .. }
        | Op::Sibling { dst, .. }
        | Op::Global { dst, .. }
        | Op::Closure { dst, .. }
        | Op::Call { dst, .. }
        | Op::CallGlobal { dst, .. }
        | Op::CallSibling { dst, .. }
        | Op::OnArray { dst, .. }
        | Op::Native { dst, .. }
        | Op::Construct { dst, .. }
        | Op::Array { dst, .. }
        | Op::Arg { dst, .. }
        | Op::Add { dst, .. }
        | Op::AddInt { dst, .. }
        | Op::SubInt { dst, .. }
        | Op::ModInt { dst, .. }
        | Op::Index { dst, .. } => Some(dst),
        _ => None,
    }
}

/// The registers `op` reads. A range whose length the instruction does not
/// carry is taken to reach the end of the frame.
fn reads(proto: &Proto, op: Op, mut read: impl FnMut(u32)) {
    let mut range = |from: u32, len: u32| (from..from + len).for_each(&mut read);
    let locals = |sources: &[Source]| {
        sources
            .iter()
            .filter_map(|s| match s {
                Source::Local(slot) => Some(*slot),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    match op {
        Op::Move { src, .. }
        | Op::Take { src, .. }
        | Op::Return { src }
        | Op::Unless { src, .. }
        | Op::UnlessCon { src, .. }
        | Op::UnlessLit { src, .. }
        | Op::Arg { src, .. }
        | Op::Unary { src, .. }
        | Op::Cell { src, .. }
        | Op::Read { src, .. }
        | Op::Field { src, .. }
        | Op::Raise { src } => range(src, 1),
        Op::Closure { child, .. } => {
            for slot in locals(&proto.children[child as usize].1) {
                range(slot, 1);
            }
        }
        Op::Group { group, .. } => {
            for slot in locals(&proto.groups[group as usize].captures) {
                range(slot, 1);
            }
        }
        Op::Call { base, argc, .. } | Op::TailCall { base, argc } => range(base, argc + 1),
        Op::CallGlobal { base, argc, .. } => range(base + 1, argc),
        Op::TailGlobal {
            base, argc, keep, ..
        } => {
            for i in 0..argc {
                let kept = i < u32::BITS && keep & (1 << i) != 0;
                range(if kept { i } else { base + 1 + i }, 1);
            }
        }
        Op::CallSibling { base, .. } => range(base, proto.registers - base),
        Op::TailSibling { base, argc, .. } => range(base, argc),
        Op::Native { base, argc, .. } | Op::Construct { base, argc, .. } => range(base, argc),
        Op::OnArray { op, base, .. } => range(base, op.arity()),
        Op::Array { base, len, .. } => range(base, len),
        Op::UnlessCmp { a, b, .. }
        | Op::Add { a, b, .. }
        | Op::Sub { a, b, .. }
        | Op::Mul { a, b, .. }
        | Op::Mod { a, b, .. }
        | Op::Compare { a, b, .. }
        | Op::Binary { a, b, .. } => {
            range(a, 1);
            range(b, 1);
        }
        Op::UnlessCmpInt { a, .. }
        | Op::AddInt { a, .. }
        | Op::SubInt { a, .. }
        | Op::ModInt { a, .. } => range(a, 1),
        Op::Write { cell, src, .. } => {
            range(cell, 1);
            range(src, 1);
        }
        Op::Index { array, index, .. } => {
            range(array, 1);
            range(index, 1);
        }
        Op::Update {
            src, update, base, ..
        } => {
            range(src, 1);
            range(base, proto.updates[update as usize].len() as u32);
        }
        Op::Dispatch => range(0, 1),
        Op::Int { .. }
        | Op::Const { .. }
        | Op::Captured { .. }
        | Op::Sibling { .. }
        | Op::Global { .. }
        | Op::Unbound { .. }
        | Op::Jump { .. }
        | Op::Handler { .. }
        | Op::PopHandler
        | Op::NoMatch => {}
    }
}
