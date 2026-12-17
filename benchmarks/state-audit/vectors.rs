use states::*;
use std::fs::File;
use std::io::{BufWriter, Write};

fn csv(input: &str) -> Option<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut mode = Mode::Start;
    for ch in input.chars() {
        let token = match ch {
            '"' => Token::Quote,
            ',' => Token::Comma,
            '\n' => Token::Newline,
            _ => Token::Text,
        };
        let action = step(mode.clone(), token);
        match action {
            Action::Reject => return None,
            Action::Copy | Action::Escape => field.push(ch),
            Action::Open | Action::Close => (),
            Action::Field => row.push(std::mem::take(&mut field)),
            Action::Record => {
                // The default reader skips empty physical lines.
                if mode != Mode::Start || !row.is_empty() {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
            }
        }
        mode = advance(mode, action);
    }
    if !valid_end(mode.clone()) {
        return None;
    }
    if mode != Mode::Start || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Some(rows)
}

fn main() -> std::io::Result<()> {
    let mut machine = File::create("machine.txt")?;
    for mask in 0..64u32 {
        let bit = |i| mask & (1u32 << i) != 0u32;
        let left = choose(bit(0), bit(1), bit(2));
        let right = choose(bit(0), bit(3), bit(4));
        let exit = exit_parent(bit(0), bit(5), left.clone(), right.clone());
        writeln!(machine, "{mask} {left:?} {right:?} {exit}")?;
    }
    let mut traces = File::create("traces.txt")?;
    for config in 0..64u32 {
        let bit = |i| config & (1u32 << i) != 0u32;
        for events in 0..8u32 {
            let state = trace_three(
                ParallelState { left: Choice::Idle, right: Choice::Idle, exited: false },
                events & 1 != 0, events & 2 != 0, events & 4 != 0,
                bit(0), bit(1), bit(2), bit(3), bit(4),
            );
            writeln!(traces, "{config} {events} {:?} {:?} {}", state.left, state.right, state.exited)?;
        }
    }
    let mut graph = File::create("graph.txt")?;
    for mask in 0..128u32 {
        let b = |i| mask & (1u32 << i) != 0u32;
        writeln!(graph, "{}", ready(b(0), b(1), b(2), b(3), b(4), b(5), b(6)))?;
    }
    for mask in 0..4 {
        writeln!(graph, "{}", can_finish(mask & 1 != 0, mask & 2 != 0))?;
    }
    let mut output = BufWriter::new(File::create("csv.jsonl")?);
    for size in 0..=7 {
        for mut n in 0..4usize.pow(size) {
            let input: String = (0..size)
                .map(|_| {
                    let c = ['x', '"', ',', '\n'][n % 4];
                    n /= 4;
                    c
                })
                .collect();
            // Rust debug escaping is JSON-compatible for this four-character alphabet.
            match csv(&input) {
                Some(rows) => writeln!(output, r#"{{"text":{input:?},"rows":{rows:?}}}"#)?,
                None => writeln!(output, r#"{{"text":{input:?},"rows":null}}"#)?,
            }
        }
    }
    output.flush()
}
