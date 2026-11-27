//! Writes the smali of every class of a dex, or of each `classes*.dex` of an apk:
//! `<out>/<dex name>/<n>.smali`, `n` the class def's index (to compare with the usual
//! disassembler's).
//!
//! `cargo run --example smali_dump -- <input> <out>`

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

fn dump(name: &str, bytes: Vec<u8>, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let dir = out.join(name);
    std::fs::create_dir_all(&dir)?;
    let dex = engine::dex::DexFile::parse(name.to_string(), Arc::from(bytes))?;
    let mut failed = 0;
    for k in 0..dex.class_def_count() {
        let text = engine::smali::class(&dex, k);
        if text.contains("Error generating smali code: ") {
            failed += 1;
        }
        std::fs::write(dir.join(format!("{k}.smali")), text)?;
    }
    println!("{name}: {} classes, {failed} failed", dex.class_def_count());
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let (Some(input), Some(out)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: smali_dump <input> <out>");
        std::process::exit(2);
    };
    let input = Path::new(input);
    let out = Path::new(out);
    if input.extension().is_some_and(|e| e == "dex") {
        let name = input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("classes.dex");
        return dump(name, std::fs::read(input)?, out);
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(input)?)?;
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let name = e.name()?.to_string();
        let is_dex = name.starts_with("classes")
            && name.ends_with(".dex")
            && !name.contains('/')
            && name["classes".len()..name.len() - 4]
                .chars()
                .all(|c| c.is_ascii_digit());
        if is_dex {
            let mut bytes = Vec::new();
            e.read_to_end(&mut bytes)?;
            dump(&name, bytes, out)?;
        }
    }
    Ok(())
}
