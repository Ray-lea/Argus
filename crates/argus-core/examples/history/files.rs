//! Day files on disk: the packet breakdown of `--breakdown`, trace files, and the copies
//! (intact or torn) the reopen and merge timings work on.
use argus_core::Snapshot;
use std::{fs, io, path::Path};

fn read_uvar(raw: &mut &[u8]) -> Option<u64> {
    let mut out = 0u64;
    let mut shift = 0u32;
    loop {
        let (&b, rest) = raw.split_first()?;
        *raw = rest;
        out |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some(out);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// Counts and sizes the packets of a `.hist` or `.roll` body by tag. A v6 sealed chunk
/// (`tag 10`) is followed by its system and process blobs, which are also summed.
fn tally_packets(mut slice: &[u8], v6: bool) -> ([(usize, usize); 16], usize, usize) {
    let (mut by_tag, mut sys_blobs, mut proc_blobs) = ([(0, 0); 16], 0, 0);
    while let Some(&head) = slice.first() {
        let (tag, low) = (usize::from(head >> 4), head & 0x0f);
        let mut p = &slice[1..];
        let Some(len) = (if low < 15 {
            Some(usize::from(low))
        } else {
            read_uvar(&mut p).map(|v| 15 + v as usize)
        }) else {
            break;
        };
        let total = slice.len() - p.len() + len + 4;
        if total > slice.len() {
            break;
        }
        by_tag[tag].0 += 1;
        by_tag[tag].1 += total;
        let mut step = total;
        if v6 && tag == 10 && len >= 6 {
            let mut bp = &p[6..len];
            let sl = read_uvar(&mut bp).unwrap_or(0) as usize;
            let pl = read_uvar(&mut bp).unwrap_or(0) as usize;
            sys_blobs += sl;
            proc_blobs += pl;
            step += sl + pl;
            if step > slice.len() {
                break;
            }
        }
        slice = &slice[step..];
    }
    (by_tag, sys_blobs, proc_blobs)
}

fn print_tags(by_tag: &[(usize, usize); 16]) {
    for (t, &(n, bytes)) in by_tag.iter().enumerate() {
        if n > 0 {
            print!(" tag{t}=({n}, {bytes}B)");
        }
    }
}

pub fn print_dir_breakdown(dir: &Path, label: &str) {
    let mut files: Vec<(String, u64)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((e.file_name().to_string_lossy().into_owned(), m.len()))
        })
        .collect();
    files.sort();
    println!("breakdown [{label}] files: {files:?}");
    for (name, _) in &files {
        let Ok(bytes) = fs::read(dir.join(name)) else {
            continue;
        };
        let (kind, magic) = if name.ends_with(".hist") {
            ("hist", b"ARGH")
        } else if name.ends_with(".roll") {
            ("roll", b"ARGR")
        } else {
            continue;
        };
        if bytes.len() < 5 || &bytes[..4] != magic {
            continue;
        }
        let ver = bytes[4];
        let v6 = kind == "hist" && ver == 6;
        let (by_tag, sys_blobs, proc_blobs) = tally_packets(&bytes[5..], v6);
        print!("breakdown [{label}] {kind} v{ver} tags:");
        print_tags(&by_tag);
        if v6 {
            print!(" v6_sys_blobs={sys_blobs}B v6_proc_blobs={proc_blobs}B");
        }
        println!();
    }
}

pub fn read_trace_file(path: &str) -> io::Result<Vec<Snapshot>> {
    let bytes = fs::read(path)?;
    let mut rest = bytes.as_slice();
    let mut out = Vec::new();
    while rest.len() >= 4 {
        let len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        let Some(packed) = rest.get(4..4 + len) else {
            break;
        };
        let json = miniz_oxide::inflate::decompress_to_vec_zlib(packed)
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        out.push(serde_json::from_slice(&json).map_err(io::Error::other)?);
        rest = &rest[4 + len..];
    }
    Ok(out)
}

pub fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        fs::copy(entry.path(), to.join(entry.file_name()))?;
    }
    Ok(())
}

/// Cuts the end of each `.hist` and leaves garbage after each `.proc` and `.roll`, as a
/// crash in the middle of a write would.
pub fn tear(dir: &Path) -> io::Result<()> {
    use io::Write;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let ext = path.extension().and_then(|e| e.to_str());
        if ext == Some("hist") {
            let len = fs::metadata(&path)?.len();
            if len > 12 {
                fs::OpenOptions::new()
                    .write(true)
                    .open(&path)?
                    .set_len(len - 7)?;
            }
        } else if ext == Some("proc") || ext == Some("roll") {
            fs::OpenOptions::new()
                .append(true)
                .open(&path)?
                .write_all(&[0xfe; 11])?;
        }
    }
    Ok(())
}
