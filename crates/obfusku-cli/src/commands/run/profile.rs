//! `profile`: where a program's time went (`ADR-040`).

use super::super::report::pipeline_failure;
use obfusku_cli::observe_file;
use obfusku_diagnostics::{SourceId, SourceMap, Span};
use obfusku_runtime::eval::{Spot, Watcher, set_watcher};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Time between samples.
const INTERVAL: Duration = Duration::from_millis(1);
/// Rows printed per table.
const ROWS: usize = 15;

/// What was measured about one function.
#[derive(Default)]
struct Function {
    /// Its name.
    name: String,
    /// Where it is written.
    at: Span,
    /// Times it was entered.
    entries: u64,
    /// Samples taken inside it.
    ticks: u64,
}

/// Everything measured in a run.
#[derive(Default)]
struct Samples {
    /// The function and place of the instruction that is running.
    running: (usize, Span),
    /// Samples taken.
    seen: u64,
    /// Samples per source line.
    places: HashMap<(SourceId, u32), (Span, u64)>,
    /// Figures per function.
    functions: HashMap<usize, Function>,
    /// Keeps each function alive, so its address stays its own.
    held: Vec<Rc<obfusku_runtime::eval::Proto>>,
}

impl Samples {
    /// Gives the ticks since the last look to what was running.
    fn settle(&mut self, now: u64) {
        let ticks = now - self.seen;
        if ticks == 0 {
            return;
        }
        self.seen = now;
        let (id, span) = self.running;
        if let Some(function) = self.functions.get_mut(&id) {
            function.ticks += ticks;
            self.places
                .entry((span.source, span.start))
                .or_insert((span, 0))
                .1 += ticks;
        }
    }
}

/// The watcher that takes the samples.
struct Profiler {
    /// Ticks of the sampling timer.
    clock: Arc<AtomicU64>,
    /// Where they are collected.
    samples: Rc<RefCell<Samples>>,
}

impl Watcher for Profiler {
    fn before(&mut self, spot: &Spot<'_>) {
        let mut samples = self.samples.borrow_mut();
        samples.settle(self.clock.load(Ordering::Relaxed));
        let id = Rc::as_ptr(spot.proto()) as usize;
        if spot.is_entry() {
            if !samples.functions.contains_key(&id) {
                samples.held.push(Rc::clone(spot.proto()));
                let function = Function {
                    name: spot.function().to_string(),
                    at: spot.function_span(),
                    ..Function::default()
                };
                samples.functions.insert(id, function);
            }
            if let Some(function) = samples.functions.get_mut(&id) {
                function.entries += 1;
            }
        }
        samples.running = (id, spot.span());
    }
}

/// `profile <file|project> [-- args]`: the program's own output, then the
/// report on stderr.
pub(crate) fn profile(path: &Path, args: &[String]) -> ExitCode {
    let clock = Arc::new(AtomicU64::new(0));
    let samples = Rc::new(RefCell::new(Samples::default()));
    let ticking = Arc::clone(&clock);
    // Elapsed time rather than a count of sleeps, which oversleep.
    std::thread::spawn(move || {
        let start = Instant::now();
        loop {
            std::thread::sleep(INTERVAL);
            ticking.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
    });
    let mut sources = SourceMap::new();
    let mut started = Instant::now();
    let outcome = observe_file(path, args, |map| {
        sources = map.clone();
        started = Instant::now();
        set_watcher(Some(Box::new(Profiler {
            clock: Arc::clone(&clock),
            samples: Rc::clone(&samples),
        })));
    });
    let elapsed = started.elapsed();
    set_watcher(None);
    let code = match outcome {
        Ok((value, _)) => {
            println!("{}", obfusku_runtime::show(&value.0));
            ExitCode::SUCCESS
        }
        Err(failure) => pipeline_failure(failure),
    };
    let mut samples = samples.borrow_mut();
    samples.settle(clock.load(Ordering::Relaxed));
    report(&samples, &sources, elapsed);
    code
}

/// `file line` and the text of it.
fn place(sources: &SourceMap, span: Span) -> (String, String) {
    if span.source.0 as usize >= sources.file_count() || span == Span::default() {
        return ("?".to_string(), String::new());
    }
    let line = sources.line_col(span.source, span.start).line;
    let file = if span.source.0 == 0 {
        format!("line {line}")
    } else {
        format!("import line {line}")
    };
    let text = sources.line_text(span.source, line).unwrap_or("").trim();
    (file, text.chars().take(60).collect())
}

/// Prints the tables.
fn report(samples: &Samples, sources: &SourceMap, elapsed: Duration) {
    let total: u64 = samples.functions.values().map(|f| f.ticks).sum();
    eprintln!("\nprofile: {:.3} s", elapsed.as_secs_f64());
    if total == 0 {
        eprintln!("too short to sample");
        return;
    }
    let percent = |ticks: u64| ticks as f64 * 100.0 / total as f64;

    let mut lines: HashMap<(String, String), u64> = HashMap::new();
    for (span, ticks) in samples.places.values() {
        *lines.entry(place(sources, *span)).or_default() += ticks;
    }
    let mut lines: Vec<_> = lines.into_iter().collect();
    lines.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    eprintln!("\n  time  line");
    for ((at, text), ticks) in lines.into_iter().take(ROWS) {
        eprintln!("{:5.1}%  {at}: {text}", percent(ticks));
    }

    let mut functions: Vec<_> = samples.functions.values().collect();
    functions.sort_by(|a, b| b.ticks.cmp(&a.ticks).then_with(|| a.name.cmp(&b.name)));
    eprintln!("\n  time     entered  function");
    for f in functions.into_iter().filter(|f| f.ticks > 0).take(ROWS) {
        let (at, _) = place(sources, f.at);
        eprintln!(
            "{:5.1}%  {:>10}  {} ({at})",
            percent(f.ticks),
            f.entries,
            f.name
        );
    }
}
