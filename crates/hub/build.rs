//! Embeds every file under `static/` into the binary: `$OUT_DIR/static_files.rs` holds
//! `STATIC_FILES: &[(path, hash, bytes, gzip bytes)]`, so the browser's ES modules are served without
//! a route each. The gzip form is made here, once and at the best level; it is empty for a file that
//! gzip does not make clearly smaller (the images).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// FNV-1a: an ETag only needs to change when the file does.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(bytes).unwrap();
    let z = e.finish().unwrap();
    if z.len() * 10 < bytes.len() * 9 {
        z
    } else {
        Vec::new()
    }
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("static");
    println!("cargo:rerun-if-changed=static");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut src = String::from("pub static STATIC_FILES: &[(&str, &str, &[u8], &[u8])] = &[\n");
    for (i, f) in files.iter().enumerate() {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = f
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = std::fs::read(f).unwrap();
        let gz = out.join(format!("static-{i}.gz"));
        std::fs::write(&gz, gzip(&bytes)).unwrap();
        writeln!(
            src,
            "    ({rel:?}, \"{:016x}\", include_bytes!({:?}), include_bytes!({:?})),",
            fnv(&bytes),
            f.display().to_string(),
            gz.display().to_string()
        )
        .unwrap();
    }
    src.push_str("];\n");
    std::fs::write(out.join("static_files.rs"), src).unwrap();
}
