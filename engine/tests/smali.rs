//! The smali of classes made for the disassembler's corner cases, byte for byte as the
//! usual disassembler writes them (lines ending in `\n`). `tools/smali`: `Edge.smali`
//! and `Ann.smali` assembled (`Asm.java`) give `edge.dex`; `patch_shared.py` and
//! `patch_duplicates.py` make `edge2.dex` and `edge3.dex` of it (what no assembler
//! writes: switches sharing a payload, a payload no switch names, an opcode of no
//! version, duplicate fields and methods); `Oracle.java` wrote the expected texts.

use std::path::PathBuf;
use std::sync::Arc;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/smali")
        .join(name)
}

fn check(dex: &str, class: u32, expected: &str) {
    let bytes = std::fs::read(data(dex)).unwrap();
    let dex = engine::dex::DexFile::parse(dex.into(), Arc::from(bytes)).unwrap();
    let want = std::fs::read_to_string(data(expected)).unwrap();
    let got = engine::smali::class(&dex, class);
    if got != want {
        let first = got
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(got.lines().count().min(want.lines().count()));
        panic!(
            "{expected}: first difference at line {}:\n got: {:?}\nwant: {:?}",
            first + 1,
            got.lines().nth(first),
            want.lines().nth(first)
        );
    }
}

#[test]
fn corner_cases() {
    check("edge.dex", 0, "ann.smali");
    check("edge.dex", 1, "edge.smali");
}

#[test]
fn shared_and_unnamed_payloads_unknown_opcodes() {
    check("edge2.dex", 1, "edge2.smali");
}

#[test]
fn duplicate_methods() {
    check("edge3.dex", 1, "edge3.smali");
}
