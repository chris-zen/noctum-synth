//! Checks where a linked firmware put its code, so that a layout mistake fails
//! the build instead of only making the synth slower or larger.
//!
//! It fails when:
//! - code with an audio deadline can call into D2 SRAM;
//! - a name rule of the `.d2` section matches no function any more;
//! - ITCM is nearly empty, so the marked functions did not land there.
//!
//! `--calls` also lists the functions that ITCM code calls outside ITCM. A new
//! per-sample helper without `#[audio_rate]` shows up there. Calls through
//! pointers are not followed.
//!
//! usage: check-layout <elf> <linker script> [--screen] [--calls]

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    process::{Command, ExitCode},
};

const ITCM_END: u32 = 0x0001_0000;
const D2_CODE: std::ops::Range<u32> = 0x3000_8000..0x3004_8000;
const ITCM_MINIMUM: u32 = 16 * 1024;
const ITCM_SIZE: u32 = 64 * 1024;
/// Rules for code that a build without the screen does not have.
const SCREEN_RULES: [&str; 5] = [
    "noctum_micro2ui",
    "synth_prophet_rev2_panel",
    "u8g2",
    "embedded_graphics",
    "lcd_async",
];
/// The linker's jump stubs carry their target's name behind this.
const THUNK: &str = "__Thumbv7ABSLongThunk_";

struct Function {
    address: u32,
    name: String,
    calls: BTreeSet<String>,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [elf, script, flags @ ..] = arguments.as_slice() else {
        eprintln!("usage: check-layout <elf> <linker script> [--screen] [--calls]");
        return ExitCode::FAILURE;
    };
    let flag = |name: &str| flags.iter().any(|flag| flag == name);
    match check(elf, script, flag("--screen"), flag("--calls")) {
        Ok(problems) if problems.is_empty() => ExitCode::SUCCESS,
        Ok(problems) => {
            for problem in problems {
                eprintln!("layout: {problem}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("layout: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The problems found in `elf`, after printing how full ITCM is.
fn check(elf: &str, script: &str, screen: bool, list_calls: bool) -> Result<Vec<String>, String> {
    let functions = read_functions(elf)?;
    let script = fs::read_to_string(script).map_err(|error| format!("{script}: {error}"))?;
    let used = itcm_bytes(elf)?;
    println!(
        "layout: ITCM {} of {} KiB",
        used.div_ceil(1024),
        ITCM_SIZE / 1024
    );

    let mut problems = Vec::new();
    if used < ITCM_MINIMUM {
        problems.push(format!(
            "only {used} bytes in ITCM: the marked functions did not land there"
        ));
    }
    for (name, caller) in audio_calls_into_d2(&functions) {
        problems.push(format!(
            "audio code reaches {} in D2, from {}",
            readable(&name),
            readable(&caller)
        ));
    }
    for rule in unmatched_d2_rules(&script, &functions, screen) {
        problems.push(format!(
            "the D2 rule `{rule}` matches nothing: was the code renamed?"
        ));
    }
    if list_calls {
        for name in calls_leaving_itcm(&functions) {
            println!("layout: ITCM code calls {}", readable(&name));
        }
    }
    Ok(problems)
}

fn run(program: &str, arguments: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{program} failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn itcm_bytes(elf: &str) -> Result<u32, String> {
    let sections = run("arm-none-eabi-size", &["-A", elf])?;
    let line = sections.lines().find(|line| line.starts_with(".itcm "));
    let size = line.and_then(|line| line.split_whitespace().nth(1)?.parse().ok());
    size.ok_or_else(|| "no .itcm section".into())
}

/// Every function by name, with the functions it calls directly.
fn read_functions(elf: &str) -> Result<BTreeMap<String, Function>, String> {
    let listing = run("arm-none-eabi-objdump", &["-d", "--no-show-raw-insn", elf])?;
    let mut functions = BTreeMap::new();
    let mut current: Option<Function> = None;
    for line in listing.lines() {
        if let Some((address, name)) = function_header(line) {
            if let Some(done) = current.take() {
                functions.insert(done.name.clone(), done);
            }
            current = (!name.starts_with(THUNK)).then(|| Function {
                address,
                name: name.into(),
                calls: BTreeSet::new(),
            });
        } else if let (Some(function), Some(target)) = (current.as_mut(), call_target(line))
            && target != function.name
        {
            function.calls.insert(target.into());
        }
    }
    if let Some(done) = current {
        functions.insert(done.name.clone(), done);
    }
    Ok(functions)
}

/// `00000020 <name>:`
fn function_header(line: &str) -> Option<(u32, &str)> {
    let (address, rest) = line.split_once(" <")?;
    let name = rest.strip_suffix(">:")?;
    Some((u32::from_str_radix(address, 16).ok()?, name))
}

/// The function a branch instruction goes to, if it is a call or a tail call.
fn call_target(line: &str) -> Option<&str> {
    let mut fields = line.split('\t').skip(1);
    let mnemonic = fields.next()?.trim();
    if !matches!(mnemonic, "bl" | "blx" | "b" | "b.w") {
        return None;
    }
    let target = fields.next()?.split_once('<')?.1.strip_suffix('>')?;
    // An offset into a function is a jump within one, not a call.
    (!target.contains('+')).then(|| target.strip_prefix(THUNK).unwrap_or(target))
}

/// Functions in D2 that audio code can reach, each with its caller. The audio
/// code is what is in ITCM and whatever calls the engine's block function.
fn audio_calls_into_d2(functions: &BTreeMap<String, Function>) -> Vec<(String, String)> {
    let mut pending: Vec<&Function> = functions
        .values()
        .filter(|function| {
            (function.address < ITCM_END && !function.name.starts_with("__"))
                || function
                    .calls
                    .iter()
                    .any(|call| call.contains("process_interleaved"))
        })
        .collect();
    let mut seen: BTreeSet<&str> = pending.iter().map(|f| f.name.as_str()).collect();
    let mut found = Vec::new();
    while let Some(caller) = pending.pop() {
        for name in &caller.calls {
            let Some(function) = functions.get(name) else {
                continue;
            };
            if !seen.insert(&function.name) {
                continue;
            }
            if D2_CODE.contains(&function.address) {
                found.push((function.name.clone(), caller.name.clone()));
            } else {
                pending.push(function);
            }
        }
    }
    found
}

/// Lines of the `.d2` section none of whose patterns matches a function in D2.
fn unmatched_d2_rules(
    script: &str,
    functions: &BTreeMap<String, Function>,
    screen: bool,
) -> Vec<String> {
    let in_d2: Vec<String> = functions
        .values()
        .filter(|function| D2_CODE.contains(&function.address))
        .map(|function| format!(".text.{}", function.name))
        .collect();
    let body = script
        .split_once(".d2 : ALIGN")
        .and_then(|(_, rest)| rest.split_once("} > D2_CODE"))
        .map_or("", |(body, _)| body);
    let rules: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix("*(")?.strip_suffix(')'))
        .filter(|rule| rule.starts_with(".text."))
        .collect();
    if rules.is_empty() {
        return vec!["(no `.d2` rules found in the linker script)".into()];
    }
    rules
        .into_iter()
        .filter(|rule| screen || !SCREEN_RULES.iter().any(|name| rule.contains(name)))
        .filter(|rule| {
            !rule
                .split_whitespace()
                .any(|pattern| in_d2.iter().any(|section| matches(pattern, section)))
        })
        .map(str::to_owned)
        .collect()
}

/// A linker-script pattern, where `*` stands for any text.
fn matches(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((head, tail)) => text.strip_prefix(head).is_some_and(|rest| {
            (0..=rest.len()).any(|start| rest.get(start..).is_some_and(|rest| matches(tail, rest)))
        }),
    }
}

/// Functions called from ITCM that are not in it.
fn calls_leaving_itcm(functions: &BTreeMap<String, Function>) -> BTreeSet<String> {
    functions
        .values()
        .filter(|function| function.address < ITCM_END)
        .flat_map(|function| &function.calls)
        .filter(|name| {
            functions
                .get(*name)
                .is_some_and(|called| called.address >= ITCM_END)
        })
        .cloned()
        .collect()
}

/// A legacy-mangled name as a path, without its hash.
fn readable(name: &str) -> String {
    let Some(mut rest) = name.strip_prefix("_ZN") else {
        return name.into();
    };
    let mut parts = Vec::new();
    loop {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Some(length) = rest[..digits].parse::<usize>().ok() else {
            break;
        };
        let Some(part) = rest.get(digits..digits + length) else {
            break;
        };
        parts.push(part);
        rest = &rest[digits + length..];
    }
    if parts.last().is_some_and(|part| part.len() == 17) {
        parts.pop();
    }
    parts
        .join("::")
        .replace("$LT$", "<")
        .replace("$GT$", ">")
        .replace("$u20$", " ")
        .replace("$C$", ",")
        .replace("..", "::")
}
