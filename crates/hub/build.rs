//! Embeds every file under `static/` into the binary: `$OUT_DIR/static_files.rs` holds
//! `STATIC_FILES: &[(path, hash, bytes, gzip bytes)]`, so the browser's ES modules are served without
//! a route each. The gzip form is made here, once and at the best level; it is empty for a file that
//! gzip does not make clearly smaller (the images).
//! `FILES_HASH` is the hash of all of them. In `index.html`, the addresses of the files get `f/HASH/`
//! in front, so that a browser can keep the files: a changed file has a new address.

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
    fnv_more(0xcbf2_9ce4_8422_2325, bytes)
}

fn fnv_more(start: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(start, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The page with `f/HASH/` in front of the addresses of its files. The manifest and the icon of the
/// Home Screen stay where they are: a phone keeps their address for a long time.
fn versioned(page: &str, hash: &str) -> String {
    let mut s = page.to_owned();
    for at in [
        "href=\"css/",
        "href=\"vendor/",
        "href=\"icon.svg",
        "src=\"js/",
        "src=\"vendor/",
    ] {
        assert!(s.contains(at), "index.html has no {at}");
        let (attr, file) = at.split_once('"').unwrap();
        s = s.replace(at, &format!("{attr}\"f/{hash}/{file}"));
    }
    s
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
    let name = |f: &Path| {
        f.strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    };
    let hash = files.iter().fold(fnv(b""), |h, f| {
        let bytes = std::fs::read(f).unwrap();
        // the length too, so that bytes cannot move from one file to the next without a change
        let head = format!("\0{}\0{}\0", name(f), bytes.len());
        fnv_more(fnv_more(h, head.as_bytes()), &bytes)
    });
    let hash = format!("{hash:016x}");
    let mut src = format!("pub const FILES_HASH: &str = \"{hash}\";\n");
    src.push_str("pub static STATIC_FILES: &[(&str, &str, &[u8], &[u8])] = &[\n");
    for (i, f) in files.iter().enumerate() {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = name(f);
        let mut bytes = std::fs::read(f).unwrap();
        let mut from = f.clone();
        if rel == "index.html" {
            bytes = versioned(std::str::from_utf8(&bytes).unwrap(), &hash).into_bytes();
            from = out.join("index.html");
            std::fs::write(&from, &bytes).unwrap();
        }
        let gz = out.join(format!("static-{i}.gz"));
        std::fs::write(&gz, gzip(&bytes)).unwrap();
        writeln!(
            src,
            "    ({rel:?}, \"{:016x}\", include_bytes!({:?}), include_bytes!({:?})),",
            fnv(&bytes),
            from.display().to_string(),
            gz.display().to_string()
        )
        .unwrap();
    }
    src.push_str("];\n");
    std::fs::write(out.join("static_files.rs"), src).unwrap();
}
