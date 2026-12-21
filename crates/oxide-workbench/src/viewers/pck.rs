//! Godot's packs (`.pck`): a game's files in one, as the engine exports
//! them. Only the list of files is read, wherever the pack keeps it: right
//! after the header (formats 1 and 2, Godot 3 and 4.0 to 4.4) or at an
//! offset the header gives (3 and 4, since 4.5). Written from the engine's
//! reader (`core/io/file_access_pack.cpp`).

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::Entry;

const MAGIC: &[u8; 4] = b"GDPC";
/// Pack flag: the list of files is encrypted.
const LIST_ENCRYPTED: u32 = 1;
/// File flags: its data is encrypted; a patch takes the file away; a patch
/// holds only what changed in it.
const ENCRYPTED: u32 = 1;
const REMOVED: u32 = 1 << 1;
const DELTA: u32 = 1 << 2;

pub(super) struct Pack {
    /// `Godot 4.8 pack`.
    pub name: String,
    pub entries: Vec<Entry>,
}

fn u32_of(r: &mut impl Read) -> Result<u32, String> {
    let mut b = [0; 4];
    r.read_exact(&mut b).map_err(cut)?;
    Ok(u32::from_le_bytes(b))
}

fn u64_of(r: &mut impl Read) -> Result<u64, String> {
    let mut b = [0; 8];
    r.read_exact(&mut b).map_err(cut)?;
    Ok(u64::from_le_bytes(b))
}

fn cut(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof => "the pack is cut short".into(),
        _ => e.to_string(),
    }
}

/// The pack at `path`: the engine that made it and its files.
pub(super) fn read(path: &Path) -> Result<Pack, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    parse(BufReader::new(file), len)
}

fn parse(mut r: impl Read + Seek, len: u64) -> Result<Pack, String> {
    let mut magic = [0; 4];
    r.read_exact(&mut magic).map_err(cut)?;
    if &magic != MAGIC {
        return Err("not a Godot pack".into());
    }
    let format = u32_of(&mut r)?;
    let (major, minor, _patch) = (u32_of(&mut r)?, u32_of(&mut r)?, u32_of(&mut r)?);
    let name = format!("Godot {major}.{minor} pack");
    let mut flags = 0;
    match format {
        1 => {}
        2..=4 => {
            flags = u32_of(&mut r)?;
            let _files_start = u64_of(&mut r)?;
        }
        _ => return Err(format!("{name} in a newer format ({format})")),
    }
    if format >= 3 {
        let at = u64_of(&mut r)?;
        r.seek(SeekFrom::Start(at)).map_err(cut)?;
    } else {
        // Sixteen reserved numbers.
        r.read_exact(&mut [0; 64]).map_err(cut)?;
    }
    let count = u32_of(&mut r)?;
    if flags & LIST_ENCRYPTED != 0 {
        return Err(format!(
            "{name}, its list of {} is encrypted",
            crate::language::counted(count as usize, "file", "files")
        ));
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let n = u32_of(&mut r)?;
        if n as u64 > len {
            return Err("the pack is cut short".into());
        }
        let mut name = vec![0; n as usize];
        r.read_exact(&mut name).map_err(cut)?;
        // Padded with zeros to a multiple of four.
        while name.last() == Some(&0) {
            name.pop();
        }
        let _offset = u64_of(&mut r)?;
        let size = u64_of(&mut r)?;
        r.read_exact(&mut [0; 16]).map_err(cut)?; // Its MD5.
        let flags = if format >= 2 { u32_of(&mut r)? } else { 0 };
        let name = String::from_utf8_lossy(&name);
        entries.push(Entry {
            // Format 1 to early 4 write the engine's `res://` before each.
            name: name.strip_prefix("res://").unwrap_or(&name).to_string(),
            size,
            note: if flags & REMOVED != 0 {
                Some("removed by this patch")
            } else if flags & DELTA != 0 {
                Some("changes only")
            } else if flags & ENCRYPTED != 0 {
                Some("encrypted")
            } else {
                None
            },
        });
    }
    Ok(Pack { name, entries })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// A pack in `format` with these files (name, size, flags), as the
    /// engine writes it.
    fn pack(format: u32, flags: u32, files: &[(&str, u64, u32)]) -> Vec<u8> {
        let mut v = MAGIC.to_vec();
        for n in [format, 4, 2, 1] {
            v.extend(n.to_le_bytes());
        }
        if format >= 2 {
            v.extend(flags.to_le_bytes());
            v.extend(0u64.to_le_bytes());
        }
        if format >= 3 {
            // The list after some data, where the header says.
            v.extend((v.len() as u64 + 8 + 100).to_le_bytes());
            v.extend([7; 100]);
        } else {
            v.extend([0; 64]);
        }
        v.extend((files.len() as u32).to_le_bytes());
        for (name, size, flags) in files {
            let padded = name.len().next_multiple_of(4);
            v.extend((padded as u32).to_le_bytes());
            v.extend(name.as_bytes());
            v.resize(v.len() + padded - name.len(), 0);
            v.extend(0u64.to_le_bytes());
            v.extend(size.to_le_bytes());
            v.extend([0; 16]);
            if format >= 2 {
                v.extend(flags.to_le_bytes());
            }
        }
        v
    }

    fn list(data: &[u8]) -> Result<Pack, String> {
        parse(Cursor::new(data), data.len() as u64)
    }

    #[test]
    fn every_format_lists_its_files() {
        for format in 1..=4 {
            let data = pack(
                format,
                2,
                &[("res://icon.svg", 995, 0), ("scenes/héros.tscn", 12, 0)],
            );
            let p = list(&data).unwrap_or_else(|e| panic!("format {format}: {e}"));
            assert_eq!(p.name, "Godot 4.2 pack");
            let files: Vec<(&str, u64)> = p.entries.iter().map(|e| (&*e.name, e.size)).collect();
            assert_eq!(files, [("icon.svg", 995), ("scenes/héros.tscn", 12)]);
        }
    }

    /// The fixture's packs, which Godot 4.8 wrote.
    #[test]
    fn the_engines_own_packs_read() {
        let p = list(include_bytes!(
            "../../../../fixtures/viewers/archives/game.pck"
        ))
        .unwrap();
        assert_eq!(p.name, "Godot 4.8 pack");
        let mut files: Vec<_> = p
            .entries
            .iter()
            .map(|e| (&*e.name, e.size, e.note))
            .collect();
        files.sort_unstable();
        assert_eq!(files.len(), 7);
        assert!(files.contains(&("project.binary", 15, None)));
        assert!(files.contains(&("scenes/levels/héros-1.scn", 15, None)));
        assert!(files.contains(&("scripts/player.gdc", 15, Some("encrypted"))));
        assert!(files.contains(&("scenes/old.tscn", 0, Some("removed by this patch"))));
        let why = list(include_bytes!(
            "../../../../fixtures/viewers/archives/encrypted-list.pck"
        ))
        .err();
        assert_eq!(
            why.as_deref(),
            Some("Godot 4.8 pack, its list of 7 files is encrypted")
        );
    }

    #[test]
    fn files_say_whats_unusual_about_them() {
        let data = pack(
            4,
            2,
            &[
                ("a.gdc", 1, ENCRYPTED),
                ("b.png", 0, REMOVED),
                ("c.bin", 9, DELTA | ENCRYPTED),
            ],
        );
        let notes: Vec<_> = list(&data)
            .unwrap()
            .entries
            .iter()
            .map(|e| e.note)
            .collect();
        assert_eq!(
            notes,
            [
                Some("encrypted"),
                Some("removed by this patch"),
                Some("changes only")
            ]
        );
    }

    #[test]
    fn an_encrypted_list_another_format_and_broken_packs_say_so() {
        let why = |data: &[u8]| list(data).err().unwrap();
        assert_eq!(
            why(&pack(3, LIST_ENCRYPTED | 2, &[("a", 1, 0), ("b", 1, 0)])),
            "Godot 4.2 pack, its list of 2 files is encrypted"
        );
        assert_eq!(
            why(&pack(9, 0, &[])),
            "Godot 4.2 pack in a newer format (9)"
        );
        assert_eq!(why(b"AKPK and more"), "not a Godot pack");
        let whole = pack(2, 0, &[("a.txt", 1, 0), ("b.txt", 2, 0)]);
        for cut in 0..whole.len() {
            assert_eq!(why(&whole[..cut]), "the pack is cut short", "at {cut}");
        }
        // A name longer than the file isn't asked for.
        let mut huge = pack(2, 0, &[("a.txt", 1, 0)]);
        let at = huge.len() - 8 - 4 - 16 - 16 - 4;
        huge[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(why(&huge), "the pack is cut short");
    }
}
