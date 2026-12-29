//! `debug`: stepping through a program (`ADR-040`). Prompts and answers go
//! to stderr, so stdout stays the program's own.

use super::super::report::pipeline_failure;
use obfusku_cli::observe_file;
use obfusku_diagnostics::{SourceId, SourceMap};
use obfusku_runtime::eval::{Spot, Watcher, set_watcher};
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;

/// The debugger's commands.
const HELP: &str = "b N / d N  set or remove a breakpoint on line N
c          continue
s / n / o  step into, over, out
p name     show a value
l          show the local values
bt         show the calls that led here
q          stop the program";

/// The file stepping stops in: the entry one.
const ENTRY: SourceId = SourceId(0);

/// How far to run before stopping again.
#[derive(Clone, Copy)]
enum Until {
    /// The next breakpoint.
    Breakpoint,
    /// A new line no deeper than this.
    Line(usize),
}

/// State of one `debug` session.
struct Debugger {
    /// The program's texts.
    sources: SourceMap,
    /// Lines to stop at.
    breakpoints: BTreeSet<u32>,
    /// What the last command asked for.
    until: Until,
    /// The line last run at each depth, so returning to one is not arriving.
    lines: Vec<u32>,
    /// The last command, repeated by an empty line.
    last: String,
}

impl Watcher for Debugger {
    fn keeps_values(&self) -> bool {
        true
    }

    fn before(&mut self, spot: &Spot<'_>) {
        let depth = spot.depth();
        self.lines.resize(depth + 1, 0);
        if spot.is_entry() {
            self.lines[depth] = 0;
        }
        let span = spot.span();
        if span.source != ENTRY || span.is_empty() {
            return;
        }
        let line = self.sources.line_col(ENTRY, span.start).line;
        if std::mem::replace(&mut self.lines[depth], line) == line {
            return;
        }
        let stops = self.breakpoints.contains(&line)
            || matches!(self.until, Until::Line(deepest) if depth <= deepest);
        if stops {
            self.prompt(spot, line);
        }
    }
}

impl Debugger {
    /// Prints where execution is.
    fn show_line(&self, function: &str, line: u32) {
        let text = self.sources.line_text(ENTRY, line).unwrap_or("").trim();
        eprintln!("{function}, line {line}: {text}");
    }

    /// Reads commands until one lets the program move.
    fn prompt(&mut self, spot: &Spot<'_>, line: u32) {
        self.show_line(spot.function(), line);
        loop {
            eprint!("(debug) ");
            let _ = std::io::stderr().flush();
            let mut input = String::new();
            // End of input: let the program finish.
            if std::io::stdin().lock().read_line(&mut input).unwrap_or(0) == 0 {
                self.breakpoints.clear();
                self.until = Until::Breakpoint;
                return;
            }
            let mut command = input.trim().to_string();
            if command.is_empty() {
                command.clone_from(&self.last);
            }
            let (verb, argument) = command.split_once(' ').unwrap_or((&command, ""));
            let depth = spot.depth();
            let next = match verb {
                "c" => Some(Until::Breakpoint),
                "s" => Some(Until::Line(usize::MAX)),
                "n" => Some(Until::Line(depth)),
                "o" => Some(Until::Line(depth.saturating_sub(1))),
                _ => None,
            };
            if let Some(next) = next {
                self.until = next;
                self.last = command;
                return;
            }
            self.answer(spot, verb, argument.trim());
        }
    }

    /// Carries out a command that inspects the stopped program.
    fn answer(&mut self, spot: &Spot<'_>, verb: &str, argument: &str) {
        match (verb, argument.parse::<u32>()) {
            ("b", Ok(line)) => {
                self.breakpoints.insert(line);
            }
            ("d", Ok(line)) => {
                self.breakpoints.remove(&line);
            }
            ("p", _) => match spot.lookup(argument) {
                Some(value) => eprintln!("{argument} = {}", obfusku_runtime::show(&value)),
                None => eprintln!("no '{argument}' here"),
            },
            ("l", _) => {
                for (name, value) in spot.locals() {
                    eprintln!("{name} = {}", obfusku_runtime::show(&value));
                }
            }
            ("bt", _) => {
                for (function, at) in spot.calls() {
                    if at.source == ENTRY {
                        let line = self.sources.line_col(ENTRY, at.start).line;
                        eprintln!("{function}, called from line {line}");
                    } else {
                        eprintln!("{function}, called from an import");
                    }
                }
            }
            // Leaving from inside the machine: nothing of the program's is
            // pending, its output being flushed as it is written.
            ("q", _) => std::process::exit(0),
            _ => eprintln!("{HELP}"),
        }
    }
}

/// `debug <file|project> [-- args]`.
pub(crate) fn debug(path: &Path, args: &[String]) -> ExitCode {
    let outcome = observe_file(path, args, |map| {
        eprintln!("'h' lists the commands");
        set_watcher(Some(Box::new(Debugger {
            sources: map.clone(),
            breakpoints: BTreeSet::new(),
            until: Until::Line(usize::MAX),
            lines: Vec::new(),
            last: String::new(),
        })));
    });
    set_watcher(None);
    match outcome {
        Ok((value, _)) => {
            println!("{}", obfusku_runtime::show(&value.0));
            ExitCode::SUCCESS
        }
        Err(failure) => pipeline_failure(failure),
    }
}
