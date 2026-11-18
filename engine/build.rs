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
}
