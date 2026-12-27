//! Checks where a linked firmware put its code, so that a layout mistake fails
//! the build instead of only making the synth slower or larger.
//!
//! It fails when:
//! - code with an audio deadline can call into D2 SRAM;
//! - a name rule of the `.d2` section matches no function any more;
//! - with `--screen`, a function of a panel crate is outside D2, unless it is in
//!   one of [`PANEL_OUTSIDE_D2`]: a module that moved left its rule behind;
//! - ITCM is nearly empty, so the marked functions did not land there;
//! - a firmware that writes the QSPI flash does not have [`WRITE_ENABLE`]: then
//!   the check of those that must not would see nothing;
//! - the debug probe would load a part of it anywhere but into AXI SRAM, and so
//!   write flash.
//!
//! `--standalone` is for a firmware that runs from RAM alone, the Chimera's.
//! Without `--screen` it has no D2 code, so no rule has to match, and it fails if
//! it does; with it, only screen code may be there. It also fails if anything
//! that writes to the QSPI flash is linked, unless `--writes-flash` says that the
//! build is meant to.
//!
//! `--calls` also lists the functions that ITCM code calls outside ITCM. A new
//! per-sample helper without `#[audio_rate]` shows up there. Calls through
//! pointers are not followed.
//!
//! usage: check-layout <elf> <linker script>
//!     [--standalone [--writes-flash]] [--screen] [--calls]

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    process::{Command, ExitCode},
};

const ITCM_END: u32 = 0x0001_0000;
const AXI_SRAM: std::ops::Range<u32> = 0x2400_0000..0x2408_0000;
const D2_CODE: std::ops::Range<u32> = 0x3000_8000..0x3004_8000;
const ITCM_MINIMUM: u32 = 16 * 1024;
const ITCM_SIZE: u32 = 64 * 1024;
/// Rules for code that a build without the screen does not have.
const SCREEN_RULES: [&str; 7] = [
    "noctum_micro2ui",
    "synth_panel",
    "synth_prophet_rev2_panel",
    "synth_chimera_panel",
    "u8g2",
    "embedded_graphics",
    "lcd_async",
];
/// The crates that are the front panel.
const PANEL_CRATES: [&str; 3] = [
    "synth_panel",
    "synth_prophet_rev2_panel",
    "synth_chimera_panel",
];
/// Their modules that the audio and encoder tasks call.
const PANEL_OUTSIDE_D2: [&str; 4] = ["status", "mirror", "pattern", "encoders"];
/// The one function of the QSPI driver that every change of the flash goes
/// through. It is never inlined, unlike those that call it.
const WRITE_ENABLE: &str = "9QspiFlash12write_enable";
/// The linker's jump stubs carry their target's name behind this.
const THUNK: &str = "__Thumbv7ABSLongThunk_";

#[derive(Clone, Copy)]
enum Kind {
    /// The Rev2 firmware, part of which runs from D2 and comes from flash.
    Installed { screen: bool },
    /// Runs from what the probe loads into RAM, alone.
    Standalone { writes_flash: bool, screen: bool },
}

struct Function {
    address: u32,
    name: String,
    calls: BTreeSet<String>,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [elf, script, flags @ ..] = arguments.as_slice() else {
        eprintln!(
            "usage: check-layout <elf> <linker script> [--standalone [--writes-flash]] [--screen] [--calls]"
        );
        return ExitCode::FAILURE;
    };
    let flag = |name: &str| flags.iter().any(|flag| flag == name);
    let kind = if flag("--standalone") {
        Kind::Standalone {
            writes_flash: flag("--writes-flash"),
            screen: flag("--screen"),
        }
    } else {
        Kind::Installed {
            screen: flag("--screen"),
        }
    };
    match check(elf, script, kind, flag("--calls")) {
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
fn check(elf: &str, script: &str, kind: Kind, list_calls: bool) -> Result<Vec<String>, String> {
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
    for address in loads_outside_ram(elf)? {
        problems.push(format!("the probe would load {address:#010x}, not RAM"));
    }
    let writers = functions_that_write_flash(&functions);
    let may_write = !matches!(
        kind,
        Kind::Standalone {
            writes_flash: false,
            ..
        }
    );
    if may_write && writers.is_empty() {
        problems.push("nothing writes the flash: was `write_enable` renamed or inlined?".into());
    } else if !may_write {
        for name in writers {
            problems.push(format!("{} writes the flash", readable(name)));
        }
    }
    let (screen, other_panel) = match kind {
        Kind::Installed { screen } => (screen, "synth_chimera_panel"),
        Kind::Standalone { screen, .. } => (screen, "synth_prophet_rev2_panel"),
    };
    let rules = d2_rules(&script, |rule| {
        let is_screen = SCREEN_RULES.iter().any(|name| rule.contains(name));
        match kind {
            _ if rule.contains(other_panel) => false,
            Kind::Installed { .. } => screen || !is_screen,
            // The rest of D2 is the Rev2's.
            Kind::Standalone { .. } => screen && is_screen,
        }
    });
    if d2_rules(&script, |_| true).is_empty() {
        problems.push("no `.d2` rules found in the linker script".into());
    }
    for rule in unmatched_d2_rules(&rules, &functions) {
        problems.push(format!(
            "the D2 rule `{rule}` matches nothing: was the code renamed?"
        ));
    }
    if screen {
        for name in panel_code_outside_d2(&functions) {
            problems.push(format!("{name} is panel code that no D2 rule matches"));
        }
    }
    if matches!(kind, Kind::Standalone { .. }) {
        for name in unruled_functions_in_d2(&rules, &functions) {
            problems.push(format!("{} is in D2", readable(name)));
        }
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

/// Where the segments that hold something are loaded, for those outside RAM.
fn loads_outside_ram(elf: &str) -> Result<Vec<u32>, String> {
    let headers = run("arm-none-eabi-readelf", &["-lW", elf])?;
    let segments = parse_load_segments(&headers);
    if segments.is_empty() {
        return Err("no segments to load".into());
    }
    let is_outside = |&(address, size): &(u32, u32)| {
        size > 0 && !(AXI_SRAM.start <= address && size <= AXI_SRAM.end.saturating_sub(address))
    };
    let outside = segments.into_iter().filter(is_outside);
    Ok(outside.map(|(address, _)| address).collect())
}

/// Physical address and size in the file of every `LOAD` segment, from lines
/// such as `LOAD 0x010298 0x24000298 0x24000298 0x42784 0x42784 R E 0x10000`.
fn parse_load_segments(headers: &str) -> Vec<(u32, u32)> {
    let hex = |field: &str| u32::from_str_radix(field.trim_start_matches("0x"), 16).ok();
    headers
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == "LOAD").then_some(())?;
            let address = hex(fields.nth(2)?)?;
            Some((address, hex(fields.next()?)?))
        })
        .collect()
}

/// Functions in D2, which an installed firmware reads from flash.
fn functions_in_d2(functions: &BTreeMap<String, Function>) -> Vec<&str> {
    // Names with two underscores are the linker script's marks.
    let in_d2 = |function: &&Function| {
        D2_CODE.contains(&function.address) && !function.name.starts_with("__")
    };
    let names = functions.values().filter(in_d2);
    names.map(|function| function.name.as_str()).collect()
}

/// [`WRITE_ENABLE`] and the functions that call it, whatever the driver's own
/// ones were inlined into.
fn functions_that_write_flash(functions: &BTreeMap<String, Function>) -> Vec<&str> {
    let is_writer = |function: &&Function| {
        let mut names = function.calls.iter().chain([&function.name]);
        names.any(|name| name.contains(WRITE_ENABLE))
    };
    let writers = functions.values().filter(is_writer);
    writers.map(|function| function.name.as_str()).collect()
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

/// The lines of the `.d2` section that place code by name and that `applies`
/// picks.
fn d2_rules(script: &str, applies: impl Fn(&str) -> bool) -> Vec<&str> {
    let body = script
        .split_once(".d2 : ALIGN")
        .and_then(|(_, rest)| rest.split_once("} > D2_CODE"))
        .map_or("", |(body, _)| body);
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("*(")?.strip_suffix(')'))
        .filter(|rule| rule.starts_with(".text.") && applies(rule))
        .collect()
}

/// Whether `rule` places the function `name`.
fn places(rule: &str, name: &str) -> bool {
    let section = format!(".text.{name}");
    rule.split_whitespace()
        .any(|pattern| matches(pattern, &section))
}

/// Rules none of whose patterns matches a function in D2.
fn unmatched_d2_rules<'a>(
    rules: &[&'a str],
    functions: &BTreeMap<String, Function>,
) -> Vec<&'a str> {
    let in_d2 = functions_in_d2(functions);
    rules
        .iter()
        .copied()
        .filter(|rule| !in_d2.iter().any(|name| places(rule, name)))
        .collect()
}

/// Functions in D2 that none of `rules` put there.
fn unruled_functions_in_d2<'a>(
    rules: &[&str],
    functions: &'a BTreeMap<String, Function>,
) -> Vec<&'a str> {
    let mut in_d2 = functions_in_d2(functions);
    in_d2.retain(|name| !rules.iter().any(|rule| places(rule, name)));
    in_d2
}

/// Panel code that only draws or navigates, and is not in D2.
fn panel_code_outside_d2(functions: &BTreeMap<String, Function>) -> Vec<String> {
    let outside = |function: &&Function| !D2_CODE.contains(&function.address);
    let names = functions.values().filter(outside);
    names
        .map(|function| readable(&function.name))
        .filter(|name| {
            let mut path = name.split(|c: char| !c.is_alphanumeric() && c != '_');
            path.any(|part| PANEL_CRATES.contains(&part))
                && !path.any(|part| PANEL_OUTSIDE_D2.contains(&part))
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    const HEADERS: &str = "\
Program Headers:
  Type           Offset   VirtAddr   PhysAddr   FileSiz MemSiz  Flg Align
  LOAD           0x010000 0x30000000 0x30000000 0x00000 0x03640 RW  0x10000
  LOAD           0x010298 0x24000298 0x24000298 0x42784 0x42784 R E 0x10000
  LOAD           0x070020 0x00000020 0x24055120 0x0b9d8 0x0b9d8 R E 0x10000
  GNU_STACK      0x000000 0x00000000 0x00000000 0x00000 0x00000 RW  0";

    #[test]
    fn load_segments_are_read_by_physical_address_and_file_size() {
        assert_eq!(
            parse_load_segments(HEADERS),
            [
                (0x3000_0000, 0),
                (0x2400_0298, 0x4_2784),
                (0x2405_5120, 0xb9d8)
            ]
        );
    }

    #[test]
    fn panel_code_belongs_in_d2_unless_the_audio_task_calls_it() {
        let functions = [
            (
                0x3000_9000,
                "_ZN11synth_panel4draw4math5round17h0123456789abcdefE",
            ),
            (
                0x2400_1000,
                "_ZN11synth_panel6status8UiStatus8add_load17h0123456789abcdefE",
            ),
            (
                0x2400_2000,
                "_ZN11synth_panel3nav6values6Values3set17h0123456789abcdefE",
            ),
            (
                0x2400_3000,
                "_ZN12noctum_micro5audio5start17h0123456789abcdefE",
            ),
        ];
        let functions = functions.map(|(address, name)| {
            let function = Function {
                address,
                name: name.into(),
                calls: BTreeSet::new(),
            };
            (function.name.clone(), function)
        });
        assert_eq!(
            panel_code_outside_d2(&BTreeMap::from(functions)),
            ["synth_panel::nav::values::Values::set"]
        );
    }

    #[test]
    fn code_in_d2_and_code_that_writes_the_flash_are_found() {
        const WRITE_ENABLE: &str = "_ZN13embassy_daisy4qspi9QspiFlash12write_enable17h0E";
        let calling = |address, name: &str, calls: &[&str]| {
            let function = Function {
                address,
                name: name.into(),
                calls: calls.iter().map(|call| (*call).into()).collect(),
            };
            (function.name.clone(), function)
        };
        let function = |address, name| calling(address, name, &[]);
        let functions = BTreeMap::from([
            function(0x2400_1000, "main"),
            function(0x3000_9000, "draw"),
            function(0x2400_2000, "_ZN13embassy_daisy4qspi9QspiFlash4read17h0E"),
            function(0x2400_3000, WRITE_ENABLE),
            // The driver's `erase_sector` was inlined into it.
            calling(0x2400_4000, "wake", &[WRITE_ENABLE]),
        ]);
        assert_eq!(functions_in_d2(&functions), ["draw"]);
        let script = ".d2 : ALIGN(32)\n{\n *(.text.*dr* .text.*x*)\n *(.text.*gone*)\n} > D2_CODE";
        let rules = d2_rules(script, |_| true);
        assert_eq!(unmatched_d2_rules(&rules, &functions), [".text.*gone*"]);
        assert!(unruled_functions_in_d2(&rules, &functions).is_empty());
        assert_eq!(unruled_functions_in_d2(&[], &functions), ["draw"]);
        assert_eq!(
            functions_that_write_flash(&functions),
            [WRITE_ENABLE, "wake"]
        );
    }
}
