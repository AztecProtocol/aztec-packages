//! Where the guest's steps go: ziskemu's count of every instruction it executed (`--disasm`),
//! mapped to the functions, lines and inlined calls of an ELF with line tables by LLVM's
//! symbolizer. Every step is counted once, in the function its instruction is in after inlining.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

/// One frame of an instruction's source location, innermost first: a function inlined into the
/// next one, down to the function the instruction is in.
struct Frame {
    function: String,
    file: String,
    line: u32,
}

/// An executed instruction: its ROM address, its steps, and the function the disassembly places
/// it in (an index into the functions).
struct Executed {
    address: u64,
    steps: u64,
    function: usize,
}

/// Parses ziskemu's disassembly with execution counts: the executed instructions, and the names of
/// the functions, from its labels other than the assembler's local `.L` labels.
fn parse_disassembly(text: &str) -> (Vec<String>, Vec<Executed>) {
    let mut functions = vec!["(before the first function)".to_string()];
    let mut executed = Vec::new();
    for line in text.lines() {
        if let Some(label) = line.strip_suffix(">:") {
            if let Some((_, name)) = label.split_once(" <")
                && !name.starts_with(".L")
            {
                functions.push(name.to_string());
            }
            continue;
        }
        let mut fields = line.split_whitespace();
        let (Some(address), Some(steps)) = (fields.next(), fields.next()) else {
            continue;
        };
        let (Some(Ok(address)), Ok(steps)) =
            (address.strip_suffix(':').map(|a| u64::from_str_radix(a, 16)), steps.parse::<u64>())
        else {
            continue;
        };
        if steps > 0 {
            executed.push(Executed { address, steps, function: functions.len() - 1 });
        }
    }
    (functions, executed)
}

/// The source frames of each address, from `symbolizer` (llvm-symbolizer) on `elf`.
fn symbolize(symbolizer: &Path, elf: &Path, addresses: &[u64]) -> Result<Vec<Vec<Frame>>> {
    let mut child = Command::new(symbolizer)
        .arg(format!("--obj={}", elf.display()))
        .arg("--inlining")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", symbolizer.display()))?;
    let input: String = addresses.iter().map(|a| format!("{a:#x}\n")).collect();
    let mut stdin = child.stdin.take().context("no stdin")?;
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;
    writer.join().map_err(|_| anyhow!("the symbolizer's writer panicked"))??;
    if !output.status.success() {
        bail!("{} failed ({})", symbolizer.display(), output.status);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let blocks: Vec<&str> = text.split("\n\n").filter(|b| !b.trim().is_empty()).collect();
    if blocks.len() != addresses.len() {
        bail!("the symbolizer gave {} locations for {} addresses", blocks.len(), addresses.len());
    }
    Ok(blocks
        .iter()
        .map(|block| {
            let lines: Vec<&str> = block.lines().collect();
            lines
                .chunks(2)
                .map(|pair| {
                    let function = pair[0].to_string();
                    // path:line:column
                    let mut location = pair.get(1).copied().unwrap_or("").rsplitn(3, ':');
                    let _column = location.next();
                    let line = location.next().and_then(|l| l.parse().ok()).unwrap_or(0);
                    let file = location.next().unwrap_or("??").to_string();
                    Frame { function, file, line }
                })
                .collect()
        })
        .collect())
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The parts of `Machine::step` in its source (`execution.rs`), by line: the fetch and decoding
/// before its match on the opcode, the macros it defines for the arms, and the arms.
struct StepSource {
    fn_line: u32,
    match_line: u32,
    end_line: u32,
    /// The first line of each arm, and its pattern.
    arms: Vec<(u32, String)>,
    /// The first and last lines of each macro, and its name.
    macros: Vec<(u32, u32, String)>,
}

impl StepSource {
    fn parse(source: &str) -> Option<StepSource> {
        let lines: Vec<&str> = source.lines().collect();
        let line_number = |index: usize| index as u32 + 1;
        let closing = |from: usize, to: usize, indentation: usize| {
            (from..to).find(|&i| indent(lines[i]) == indentation && lines[i].trim() == "}")
        };
        let fn_index = lines.iter().position(|l| l.trim_start().starts_with("fn step("))?;
        let end_index = closing(fn_index + 1, lines.len(), indent(lines[fn_index]))?;
        let match_index = (fn_index..end_index)
            .find(|&i| lines[i].trim_start().starts_with("match instruction.op"))?;
        let arm_indent = indent(lines[match_index]) + 4;
        let arms = (match_index + 1..end_index)
            .filter(|&i| {
                indent(lines[i]) == arm_indent && lines[i].trim_start().starts_with("Op::")
            })
            .map(|i| {
                let pattern = lines[i].trim().split(" =>").next().unwrap_or("");
                (line_number(i), pattern.split(" {").next().unwrap_or("").into())
            })
            .collect();
        let mut macros = Vec::new();
        for (i, line) in lines.iter().enumerate().take(match_index).skip(fn_index) {
            if let Some(rest) = line.trim_start().strip_prefix("macro_rules! ") {
                let end = closing(i + 1, match_index, indent(line))?;
                let name = rest.trim_end_matches('{').trim();
                macros.push((line_number(i), line_number(end), format!("{name}!, of the arms")));
            }
        }
        Some(StepSource {
            fn_line: line_number(fn_index),
            match_line: line_number(match_index),
            end_line: line_number(end_index),
            arms,
            macros,
        })
    }

    /// The part of `step` that `line` is in.
    fn part(&self, line: u32) -> String {
        if let Some((_, _, name)) = self.macros.iter().find(|(s, e, _)| (*s..=*e).contains(&line)) {
            return name.clone();
        }
        match line {
            0 => "(no source line)".into(),
            l if l == self.fn_line || l == self.end_line => "entering and leaving step".into(),
            l if l < self.fn_line || l > self.end_line => format!("line {l}, outside step"),
            l if l < self.match_line => "fetching, decoding, resolving the operands".into(),
            l if l == self.match_line => "the match on the opcode".into(),
            l => self
                .arms
                .iter()
                .rev()
                .find(|(first, _)| *first <= l)
                .map_or_else(|| format!("line {l}"), |(_, arm)| arm.clone()),
        }
    }
}

/// `path` without the directories that only say where it was built: relative to the workspace, or
/// from the standard library's or the registry's directory.
fn short_path(path: &str) -> &str {
    for marker in ["/library/", "/registry/src/"] {
        if let Some(i) = path.find(marker) {
            return &path[i + 1..];
        }
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    workspace
        .and_then(|w| Path::new(path).strip_prefix(w).ok())
        .and_then(Path::to_str)
        .unwrap_or(path)
}

fn truncated(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        text.to_string()
    } else {
        text.chars().take(chars - 1).chain(std::iter::once('…')).collect()
    }
}

fn print_top(title: &str, rows: HashMap<String, u64>, total: u64, top: usize) {
    let mut rows: Vec<(String, u64)> = rows.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    println!("\n{title}");
    for (name, steps) in rows.into_iter().take(top) {
        println!("{steps:>13} {:>6.2}%  {name}", 100.0 * steps as f64 / total as f64);
    }
}

/// Prints where the steps of ziskemu's `disassembly` of `elf` go: by function, by part of
/// `Machine::step` (its fetch, and the arms of its match on the opcode), by source line and by
/// innermost inlined function, `top` rows each.
pub fn print(elf: &Path, symbolizer: &Path, disassembly: &str, top: usize) -> Result<u64> {
    let (functions, executed) = parse_disassembly(disassembly);
    let total: u64 = executed.iter().map(|e| e.steps).sum();
    // ZisK splits some RISC-V instructions into several of its own, at the following addresses.
    let mut addresses: Vec<u64> = executed.iter().map(|e| e.address & !3).collect();
    addresses.sort_unstable();
    addresses.dedup();
    let frames: HashMap<u64, Vec<Frame>> =
        addresses.iter().copied().zip(symbolize(symbolizer, elf, &addresses)?).collect();

    let mut sources: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut source_line = |file: &str, line: u32| -> String {
        let lines = sources.entry(file.to_string()).or_insert_with(|| {
            std::fs::read_to_string(file).ok().map(|s| s.lines().map(str::to_string).collect())
        });
        lines
            .as_ref()
            .and_then(|lines| lines.get((line as usize).checked_sub(1)?))
            .map_or_else(String::new, |l| l.trim().to_string())
    };
    let mut step_source: Option<Option<StepSource>> = None;

    let mut by_function: HashMap<String, u64> = HashMap::new();
    let mut by_step_part: HashMap<String, u64> = HashMap::new();
    let mut by_line: HashMap<String, u64> = HashMap::new();
    let mut by_inlined: HashMap<String, u64> = HashMap::new();
    let mut lines_text: HashMap<(String, u32), String> = HashMap::new();
    for e in &executed {
        let function = &functions[e.function];
        *by_function.entry(truncated(function, 150)).or_default() += e.steps;
        let frames = &frames[&(e.address & !3)];
        let (Some(innermost), Some(outermost)) = (frames.first(), frames.last()) else {
            continue;
        };
        let text = lines_text
            .entry((outermost.file.clone(), outermost.line))
            .or_insert_with(|| source_line(&outermost.file, outermost.line));
        let line = format!("{}:{}", short_path(&outermost.file), outermost.line);
        *by_line.entry(truncated(&format!("{line:<44} {text}"), 150)).or_default() += e.steps;
        // The symbolizer names the outermost frame from the symbol table, whose assembler labels
        // can hide the function's name; the disassembly's name skips them.
        let innermost_function =
            if frames.len() == 1 { function.as_str() } else { innermost.function.as_str() };
        let inlined = format!("{innermost_function} ({})", short_path(&innermost.file));
        *by_inlined.entry(truncated(&inlined, 150)).or_default() += e.steps;
        if function.contains("execution::Machine") && function.ends_with(">::step") {
            let parts = step_source.get_or_insert_with(|| {
                std::fs::read_to_string(&outermost.file).ok().and_then(|s| StepSource::parse(&s))
            });
            if let Some(parts) = parts {
                *by_step_part.entry(parts.part(outermost.line)).or_default() += e.steps;
            }
        }
    }

    println!("steps: {total}");
    print_top("by function, with what is inlined into it:", by_function, total, top);
    print_top(
        "Machine::step, by part (its fetch, and the arms of its match on the opcode; the functions \
         it calls that are not inlined are counted above, not here):",
        by_step_part,
        total,
        top,
    );
    print_top("by source line, in the function that holds it after inlining:", by_line, total, top);
    print_top("by innermost inlined function:", by_inlined, total, top);
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_counts_and_functions() {
        let text = "Disassembly with execution counts:\nZisK Disassembly\n\n  00001000:             1  \
                    copyb 0, 0\n0000000000001018 <.L0>:\n  00001018:             2  copyb x1\n\n\
                    0000000090000000 <f>:\n  90000000:             3  addi  add x2\n\
                    0000000090000004 <.Lpcrel_hi1>:\n  90000004:             0  jal\n  \
                    90000008:             4  ld\n";
        let (functions, executed) = parse_disassembly(text);
        assert_eq!(functions, ["(before the first function)", "f"]);
        let rows: Vec<(u64, u64, &str)> =
            executed.iter().map(|e| (e.address, e.steps, functions[e.function].as_str())).collect();
        assert_eq!(
            rows,
            [
                (0x1000, 1, "(before the first function)"),
                (0x1018, 2, "(before the first function)"),
                (0x9000_0000, 3, "f"),
                (0x9000_0008, 4, "f"),
            ]
        );
    }

    #[test]
    fn finds_the_parts_of_step() {
        let source = "impl M {\n    fn step(\n        &mut self,\n    ) {\n        let a = fetch();\n        \
                      macro_rules! binary {\n            ($f:expr) => {{\n                x\n            \
                      }};\n        }\n\n        match instruction.op {\n            Op::Set { tag } => \
                      binary!(add),\n            Op::Mov => {\n                mov();\n            }\n        \
                      }\n    }\n}\n";
        let parts = StepSource::parse(source).unwrap();
        let named: Vec<String> = (1..=19).map(|line| parts.part(line)).collect();
        assert_eq!(named[0], "line 1, outside step");
        assert_eq!(named[1], "entering and leaving step");
        assert_eq!(named[4], "fetching, decoding, resolving the operands");
        assert_eq!(named[6], "binary!, of the arms");
        assert_eq!(named[11], "the match on the opcode");
        assert_eq!(named[12], "Op::Set");
        assert_eq!(named[14], "Op::Mov");
        assert_eq!(named[17], "entering and leaving step");
        assert_eq!(parts.part(0), "(no source line)");
    }
}
