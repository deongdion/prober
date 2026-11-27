//! Generates `engine::brand` constants from `brand/brand.toml`.

use std::{env, fs, path::PathBuf};

#[derive(serde::Deserialize)]
struct Brand {
    name: String,
    id: String,
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let brand_path = manifest_dir.join("..").join("brand").join("brand.toml");
    println!("cargo:rerun-if-changed={}", brand_path.display());

    let text = fs::read_to_string(&brand_path).expect("read brand/brand.toml");
    let brand: Brand = toml::from_str(&text).expect("parse brand/brand.toml");

    let out = format!(
        "/// Product display name.\npub const NAME: &str = {:?};\n\
         /// Stable product identifier (paths, ids).\npub const ID: &str = {:?};\n",
        brand.name, brand.id
    );
    let out_path = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("brand.rs");
    fs::write(out_path, out).expect("write brand.rs");

    // The engine's build, for stores of written code (`engine::cache`): a hash of its
    // sources, the data it holds (`include_bytes!`), the versions of what it is built
    // with, its profile and the compiler, so that a store is used only by the build that
    // wrote it.
    let src = manifest_dir.join("src");
    let data = manifest_dir.join("data");
    let lock = manifest_dir.join("..").join("Cargo.lock");
    // The workspace's manifest (its profiles) and Cargo's configuration, where present.
    let mut settings = vec![manifest_dir.join("..").join("Cargo.toml")];
    for dir in [manifest_dir.join(".."), manifest_dir.clone()] {
        for name in ["config.toml", "config"] {
            settings.push(dir.join(".cargo").join(name));
        }
    }
    settings.retain(|p| p.is_file());
    for p in &settings {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    let manifest = manifest_dir.join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", data.display());
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-changed={}", lock.display());
    println!("cargo:rerun-if-changed={}", manifest.display());
    let mut files = Vec::new();
    let mut todo = vec![src, data];
    while let Some(dir) = todo.pop() {
        for e in fs::read_dir(&dir).expect("read engine sources").flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                files.push(p);
            }
        }
    }
    files.sort();
    files.push(lock);
    files.extend(settings);
    files.push(manifest);
    // FNV-1a, 64 bits: a build is told from the builds before it, not from an attacker.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for f in &files {
        let rel = f.strip_prefix(&manifest_dir).unwrap_or(f);
        eat(rel.to_string_lossy().replace('\\', "/").as_bytes());
        eat(&[0]);
        eat(&fs::read(f).unwrap_or_default());
        eat(&[0]);
    }
    // How it is compiled (checks of overflow and assertions change what a bug gives:
    // a panic or a value), and the compiler's version.
    for v in [
        "PROFILE",
        "OPT_LEVEL",
        "DEBUG",
        "TARGET",
        "CARGO_CFG_DEBUG_ASSERTIONS",
        "CARGO_CFG_PANIC",
        "CARGO_ENCODED_RUSTFLAGS",
    ] {
        println!("cargo:rerun-if-env-changed={v}");
        eat(v.as_bytes());
        eat(&[0]);
        eat(env::var(v).unwrap_or_default().as_bytes());
        eat(&[0]);
    }
    // A profile's settings given in the environment (`CARGO_PROFILE_RELEASE_…`): those
    // that change what is compiled watched whether set or not (a build script is run
    // again only for the variables it names), for the workspace's profiles and Cargo's.
    let mut profiles = vec![
        "DEV".to_string(),
        "RELEASE".to_string(),
        "TEST".into(),
        "BENCH".into(),
    ];
    // The profiles the workspace's manifest and Cargo's configuration define (read as
    // TOML: `[profile.x]`, `profile.x.opt-level = …`, comments and all).
    let mut defined = vec![manifest_dir.join("..").join("Cargo.toml")];
    for dir in [manifest_dir.join(".."), manifest_dir.clone()] {
        defined.push(dir.join(".cargo").join("config.toml"));
        defined.push(dir.join(".cargo").join("config"));
    }
    for path in defined {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let Ok(table) = text.parse::<toml::Table>() else {
            continue;
        };
        let Some(defs) = table.get("profile").and_then(|p| p.as_table()) else {
            continue;
        };
        for name in defs.keys() {
            let name = name.to_uppercase().replace('-', "_");
            if !profiles.contains(&name) {
                profiles.push(name);
            }
        }
    }
    for p in &profiles {
        for setting in [
            "OPT_LEVEL",
            "DEBUG_ASSERTIONS",
            "OVERFLOW_CHECKS",
            "PANIC",
            "LTO",
            "CODEGEN_UNITS",
            "INHERITS",
        ] {
            println!("cargo:rerun-if-env-changed=CARGO_PROFILE_{p}_{setting}");
            println!("cargo:rerun-if-env-changed=CARGO_PROFILE_{p}_BUILD_OVERRIDE_{setting}");
        }
    }
    let mut profile: Vec<(String, String)> = env::vars()
        .filter(|(k, _)| k.starts_with("CARGO_PROFILE_"))
        .collect();
    profile.sort();
    for (k, v) in &profile {
        println!("cargo:rerun-if-env-changed={k}");
        eat(k.as_bytes());
        eat(&[0]);
        eat(v.as_bytes());
        eat(&[0]);
    }
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let version = std::process::Command::new(rustc)
        .arg("-vV")
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default();
    eat(&version);
    println!("cargo:rustc-env=ENGINE_BUILD={h:016x}");
}
