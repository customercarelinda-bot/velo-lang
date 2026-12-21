//! Check the Windows x86-64 listings produced by run.ps1. No external disassembler.
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::{env, fs};

fn function<'a>(text: &'a str, name: &str) -> &'a str {
    text.split("# Velo function ")
        .skip(1)
        .find(|f| f.lines().next() == Some(name))
        .unwrap_or_else(|| panic!("missing {name}"))
}

// Find an actual backedge through the selected instruction. Scalar tails,
// cold blocks and the loop preheader can legitimately call the runtime.
fn cycle(text: &str, pattern: &str) -> Option<(usize, usize)> {
    let code: BTreeMap<_, _> = text
        .lines()
        .filter_map(|line| {
            let line = line.strip_prefix('+')?;
            let offset = usize::from_str_radix(line.split_whitespace().next()?, 16).ok()?;
            let asm = match line.split_once("   @") {
                Some((_, tail)) => tail.split_once(' ')?.1,
                None => line.split_once("   -")?.1,
            };
            Some((offset, asm.trim()))
        })
        .collect();
    let steps: Vec<_> = code.into_iter().collect();
    for (i, &(pc, op)) in steps.iter().enumerate().rev() {
        if !op.contains(pattern) {
            continue;
        }
        let mut seen = vec![false; steps.len()];
        let mut pending = VecDeque::from([(i, 0)]);
        while let Some((j, dist)) = pending.pop_front() {
            if i == j && dist != 0 {
                return Some((pc, dist));
            }
            if j >= steps.len() || std::mem::replace(&mut seen[j], true) {
                continue;
            }
            let op = steps[j].1;
            if op.starts_with("call") || op.starts_with("ret") || op.starts_with("ud2") {
                continue;
            }
            if op.starts_with('j') {
                let address = op.split_whitespace().nth(1)?.strip_prefix("0x")?;
                let to = usize::from_str_radix(address, 16).ok()?;
                pending.push_back((steps.binary_search_by_key(&to, |s| s.0).ok()?, dist + 1));
                if op.starts_with("jmp") {
                    continue;
                }
            }
            pending.push_back((j + 1, dist + 1));
        }
    }
    None
}

fn main() {
    let dir = env::args_os()
        .nth(1)
        .expect("directory containing the listings");
    println!(
        "variant\tcase\tfunction\tretain\trelease\tget\tset\tlen\trecord_new\tmarker\tpc\tcall_free_cycle_instructions"
    );
    for variant in ["before", "after", "fast"] {
        for (case, name, pattern) in [
            ("map", "lookup", ""),
            ("io", "main", ""),
            ("strings", "main", ""),
            ("sort", "checksum", "*8]"),
            ("stencil", "neighbors", "*8]"),
            ("dot", "inner", "vmulpd"),
            ("scratch", "scratch", "vpaddq"),
            ("prefix", "prefix", "vpaddq"),
            ("matrix", "multiply", "vmulpd"),
            ("tail", "reduce", "imul"),
        ] {
            let file = Path::new(&dir).join(variant).join(format!("{case}.s"));
            let listing = fs::read_to_string(&file).unwrap();
            let f = function(&listing, name);
            let count = |s: &str| f.matches(&format!("reloc Abs8 velo_{s} ")).count();
            let counts = [
                "arc_retain",
                "arc_release",
                "words_get",
                "words_set",
                "words_len",
                "record_new",
            ]
            .map(count);
            let marker = if pattern.is_empty() {
                None
            } else {
                cycle(f, pattern)
            };
            if variant != "before" {
                if matches!(
                    case,
                    "map" | "sort" | "dot" | "stencil" | "strings" | "scratch" | "tail"
                ) {
                    assert_eq!(counts[0], 0, "{variant}/{case} retains");
                }
                if case == "map" {
                    assert_eq!(counts[5], 0);
                }
                if case == "scratch" {
                    assert_eq!(counts[1], 0);
                    assert_eq!(count("region_words_filled"), 1);
                    assert_eq!(count("region_exit"), 1);
                }
                if case == "tail" {
                    assert!(!f.contains("call velo_fn_"));
                }
                if !pattern.is_empty()
                    && (!pattern.starts_with('v')
                        || listing.lines().next().unwrap().contains(" avx,"))
                {
                    assert!(
                        marker.is_some(),
                        "{} has no call-free cycle through {pattern}",
                        file.display()
                    );
                }
            }
            let [r, d, g, s, l, o] = counts;
            let site = marker
                .map(|(pc, n)| format!("0x{pc:x}\t{n}"))
                .unwrap_or_else(|| "-\t-".into());
            println!("{variant}\t{case}\t{name}\t{r}\t{d}\t{g}\t{s}\t{l}\t{o}\t{pattern}\t{site}");
        }
    }
}
