//! Puts assets/icon.ico into the .exe. Written by hand as a .res file, which the linker
//! accepts directly, because this toolchain has no Windows resource compiler.
use std::path::Path;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes()); // header size
    for v in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0; 16]); // versions, flags, neutral language
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    // Shared by the root package and gui/, so look in both places.
    let ico = ["assets/icon.ico", "../assets/icon.ico"].into_iter().find(|p| Path::new(p).exists()).expect("assets/icon.ico");
    println!("cargo:rerun-if-changed={ico}");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let ico = std::fs::read(ico).unwrap();
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]); // every .res file starts with an empty entry

    // The group lists each image like the .ico does, but by resource id instead of file offset.
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for (id, entry) in (1..=count).zip(ico[6..].chunks(16)) {
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let (len, offset) = (number(8), number(12));
        resource(&mut res, RT_ICON, id, &ico[offset..offset + len]);
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, RT_GROUP_ICON, 1, &group);

    let path = Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
