//! Gives the Windows program its icon and the details that Explorer shows, as a `.res` file for MSVC's linker.
//! The script writes the file itself, so a build needs no resource compiler.

use std::path::Path;

const ICON: &str = "assets/prismrt-viewer.ico";
/// American English in UTF-16, the language of every text here.
const LANGUAGE: [u16; 2] = [0x0409, 0x04b0];

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=PRISM_VERSION");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let version = std::env::var("PRISM_VERSION").unwrap_or(var("CARGO_PKG_VERSION"));
    let mut res = Vec::new();
    // An empty resource at the start tells the format from an older one.
    resource(&mut res, 0, 0, 0, &[]);
    icon(&mut res, &std::fs::read(ICON).unwrap());
    resource(&mut res, 16, 1, LANGUAGE[0], &details(&version));
    let file = Path::new(&var("OUT_DIR")).join("prismrt-viewer.res");
    std::fs::write(&file, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}

fn numbers(out: &mut Vec<u8>, list: &[u16]) {
    out.extend(list.iter().flat_map(|n| n.to_le_bytes()));
}

/// Fills up to a multiple of four bytes.
fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// A resource: the lengths of its data and of its header, its type and number, its language, and the data.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, language: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    numbers(out, &[32, 0, 0xffff, kind, 0xffff, id, 0, 0, 0, language, 0, 0, 0, 0]);
    out.extend(data);
    pad(out);
}

/// The pictures of an `.ico` file, and its list of them, which names each by a number in place of its offset.
fn icon(res: &mut Vec<u8>, ico: &[u8]) {
    let mut list = ico[..6].to_vec();
    for (entry, id) in ico[6..].chunks_exact(16).zip(1..=u16::from(ico[4])) {
        let [size, offset] = [8, 12].map(|at| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize);
        resource(res, 3, id, LANGUAGE[0], &ico[offset..offset + size]);
        list.extend(&entry[..12]);
        numbers(&mut list, &[id]);
    }
    resource(res, 14, 1, LANGUAGE[0], &list);
}

/// A named block of the version details, with a value and the blocks in it. A text's length counts its letters.
fn block(name: &str, text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let length = if text { value.len() / 2 } else { value.len() };
    let mut b = Vec::new();
    numbers(&mut b, &[0, length as u16, text.into()]);
    numbers(&mut b, &name.encode_utf16().chain([0]).collect::<Vec<_>>());
    pad(&mut b);
    b.extend(value);
    for i in inner {
        pad(&mut b);
        b.extend(i);
    }
    let whole = (b.len() as u16).to_le_bytes();
    b[..2].copy_from_slice(&whole);
    b
}

fn details(version: &str) -> Vec<u8> {
    let mut n = version.split(|c: char| !c.is_ascii_digit()).map(|n| n.parse::<u16>().unwrap_or(0)).chain([0; 3]);
    let [major, minor, patch] = [(); 3].map(|_| n.next().unwrap());
    let mut fixed = Vec::new();
    // The signature and the format, the version of the file and of the product, no flags, Windows, a program.
    numbers(
        &mut fixed,
        &[
            0x04bd, 0xfeef, 0, 1, minor, major, 0, patch, minor, major, 0, patch, 0x3f, 0, 0, 0, 4, 4, 1, 0, 0, 0, 0,
            0, 0, 0,
        ],
    );
    let texts = [
        ("FileDescription", "PrismRT Viewer"),
        ("FileVersion", version),
        ("OriginalFilename", "prismrt-viewer.exe"),
        ("ProductName", "PrismRT"),
        ("ProductVersion", version),
    ];
    let texts = texts.map(|(name, text)| {
        let mut value = Vec::new();
        numbers(&mut value, &text.encode_utf16().chain([0]).collect::<Vec<_>>());
        block(name, true, &value, &[])
    });
    let mut language = Vec::new();
    numbers(&mut language, &LANGUAGE);
    let table = block(&format!("{:04X}{:04X}", LANGUAGE[0], LANGUAGE[1]), true, &[], &texts);
    let inner = [
        block("StringFileInfo", true, &[], &[table]),
        block("VarFileInfo", true, &[], &[block("Translation", false, &language, &[])]),
    ];
    block("VS_VERSION_INFO", false, &fixed, &inner)
}
