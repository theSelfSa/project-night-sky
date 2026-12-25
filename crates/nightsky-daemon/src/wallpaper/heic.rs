//! Importing macOS dynamic desktops (`.heic`): the sun or time table hides in
//! the file's XMP as `apple_desktop:solar` or `apple_desktop:h24`, a base64
//! binary property list. This reads the HEIF boxes to find the XMP item,
//! decodes the plist, and turns it into a [`dynamic::Set`] whose frame `i`
//! is the file's picture `i`; the pictures themselves are decoded by Windows
//! (it needs the HEIF and HEVC extensions) and written out as JPEGs.
//!
//! Only reading: the file is never changed.

use std::path::Path;

use base64::Engine;

use super::dynamic::{At, Frame, Set};

/// One box: its type and its body's place in the file.
#[derive(Clone, Copy, Debug)]
struct Bx<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn uint_at(b: &[u8], i: usize, n: usize) -> Option<u64> {
    let s = b.get(i..i + n)?;
    Some(s.iter().fold(0u64, |a, x| (a << 8) | *x as u64))
}

/// The boxes laid end to end in `b`.
fn boxes(b: &[u8]) -> Vec<Bx<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= b.len() {
        let Some(size) = u32_at(b, i) else { break };
        let kind: [u8; 4] = b[i + 4..i + 8].try_into().unwrap();
        let (head, size) = match size {
            1 => match uint_at(b, i + 8, 8) {
                Some(s) => (16usize, s as usize),
                None => break,
            },
            0 => (8, b.len() - i),
            s => (8, s as usize),
        };
        if size < head || i + size > b.len() {
            break;
        }
        out.push(Bx { kind, body: &b[i + head..i + size] });
        i += size;
    }
    out
}

fn find<'a>(list: &[Bx<'a>], kind: &[u8; 4]) -> Option<Bx<'a>> {
    list.iter().copied().find(|b| &b.kind == kind)
}

/// The XMP packet of a HEIF file, if it has one.
pub fn xmp(file: &[u8]) -> Option<String> {
    let top = boxes(file);
    let meta = find(&top, b"meta")?;
    // `meta` is a full box: version and flags first.
    let inner = boxes(meta.body.get(4..)?);
    let iinf = find(&inner, b"iinf")?;
    let iloc = find(&inner, b"iloc")?;
    let xmp_id = xmp_item(iinf.body)?;
    let (offset, length) = locate(iloc.body, xmp_id)?;
    let bytes = file.get(offset as usize..(offset + length) as usize)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// The id of the item whose type is `mime` with content type `application/rdf+xml`.
fn xmp_item(iinf: &[u8]) -> Option<u32> {
    let version = *iinf.first()?;
    let (count_len, start) = if version == 0 { (2, 6) } else { (4, 8) };
    let _count = uint_at(iinf, 4, count_len)?;
    for e in boxes(iinf.get(start..)?) {
        if &e.kind != b"infe" {
            continue;
        }
        let b = e.body;
        let v = *b.first()?;
        if v < 2 {
            continue;
        }
        let (id, mut i) = if v == 2 { (u16_at(b, 4)? as u32, 6) } else { (u32_at(b, 4)?, 8) };
        i += 2; // protection index
        let kind = b.get(i..i + 4)?;
        i += 4;
        if kind != b"mime" {
            continue;
        }
        // item_name, then content_type, both NUL-terminated.
        let name_end = b[i..].iter().position(|c| *c == 0)? + i;
        let ct_start = name_end + 1;
        let ct_end = b.get(ct_start..)?.iter().position(|c| *c == 0).map_or(b.len(), |p| p + ct_start);
        if &b[ct_start..ct_end] == b"application/rdf+xml" {
            return Some(id);
        }
    }
    None
}

/// Where an item's bytes are (its first extent): (offset in the file, length).
fn locate(iloc: &[u8], want: u32) -> Option<(u64, u64)> {
    let version = *iloc.first()?;
    let sizes = *iloc.get(4)?;
    let more = *iloc.get(5)?;
    let (offset_size, length_size) = ((sizes >> 4) as usize, (sizes & 15) as usize);
    let (base_size, index_size) = ((more >> 4) as usize, if version == 1 || version == 2 { (more & 15) as usize } else { 0 });
    let (count, mut i) = if version < 2 { (u16_at(iloc, 6)? as u32, 8) } else { (u32_at(iloc, 6)?, 10) };
    for _ in 0..count {
        let id = if version < 2 {
            let v = u16_at(iloc, i)? as u32;
            i += 2;
            v
        } else {
            let v = u32_at(iloc, i)?;
            i += 4;
            v
        };
        if version == 1 || version == 2 {
            i += 2; // construction method
        }
        i += 2; // data reference index
        let base = uint_at(iloc, i, base_size)?;
        i += base_size;
        let extents = u16_at(iloc, i)?;
        i += 2;
        let mut first = None;
        for _ in 0..extents {
            i += index_size;
            let off = uint_at(iloc, i, offset_size)?;
            i += offset_size;
            let len = uint_at(iloc, i, length_size)?;
            i += length_size;
            first.get_or_insert((base + off, len));
        }
        if id == want {
            return first;
        }
    }
    None
}

/// A value from a binary property list.
#[derive(Clone, Debug, PartialEq)]
pub enum Plist {
    Int(i64),
    Real(f64),
    Bool(bool),
    Str(String),
    Array(Vec<Plist>),
    Dict(Vec<(String, Plist)>),
    Other,
}

impl Plist {
    pub fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(d) => d.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Plist::Int(i) => Some(*i as f64),
            Plist::Real(r) => Some(*r),
            _ => None,
        }
    }
}

/// Reads a `bplist00`.
pub fn bplist(b: &[u8]) -> Option<Plist> {
    if !b.starts_with(b"bplist00") || b.len() < 40 {
        return None;
    }
    let t = &b[b.len() - 32..];
    let offset_size = t[6] as usize;
    let ref_size = t[7] as usize;
    let count = uint_at(t, 8, 8)? as usize;
    let top = uint_at(t, 16, 8)? as usize;
    let table = uint_at(t, 24, 8)? as usize;
    if count > 1_000_000 || offset_size == 0 || ref_size == 0 {
        return None;
    }
    let offsets: Vec<usize> = (0..count).map(|k| uint_at(b, table + k * offset_size, offset_size).map(|v| v as usize)).collect::<Option<_>>()?;
    read_object(b, &offsets, ref_size, top, 0)
}

fn read_object(b: &[u8], offsets: &[usize], ref_size: usize, index: usize, depth: u32) -> Option<Plist> {
    if depth > 32 {
        return None;
    }
    let at = *offsets.get(index)?;
    let marker = *b.get(at)?;
    let (high, low) = (marker >> 4, (marker & 15) as usize);
    // A count of 15 means the real count follows as an int object.
    let count = |at: usize| -> Option<(usize, usize)> {
        if low != 15 {
            return Some((low, at + 1));
        }
        let m = *b.get(at + 1)?;
        let n = 1usize << (m & 15);
        Some((uint_at(b, at + 2, n)? as usize, at + 2 + n))
    };
    Some(match high {
        0x0 => match marker {
            0x08 => Plist::Bool(false),
            0x09 => Plist::Bool(true),
            _ => Plist::Other,
        },
        0x1 => {
            let n = 1usize << low;
            let v = uint_at(b, at + 1, n)?;
            // Eight-byte integers are signed; the bits carry over as they are.
            Plist::Int(v as i64)
        }
        0x2 => match low {
            2 => Plist::Real(f32::from_bits(u32_at(b, at + 1)?) as f64),
            3 => Plist::Real(f64::from_bits(uint_at(b, at + 1, 8)?)),
            _ => Plist::Other,
        },
        0x5 => {
            let (n, s) = count(at)?;
            Plist::Str(String::from_utf8_lossy(b.get(s..s + n)?).into_owned())
        }
        0x6 => {
            let (n, s) = count(at)?;
            let units: Vec<u16> = (0..n).map(|k| u16_at(b, s + 2 * k)).collect::<Option<_>>()?;
            Plist::Str(String::from_utf16_lossy(&units))
        }
        0xA => {
            let (n, s) = count(at)?;
            let mut v = Vec::with_capacity(n.min(4096));
            for k in 0..n {
                let r = uint_at(b, s + k * ref_size, ref_size)? as usize;
                v.push(read_object(b, offsets, ref_size, r, depth + 1)?);
            }
            Plist::Array(v)
        }
        0xD => {
            let (n, s) = count(at)?;
            let mut d = Vec::with_capacity(n.min(4096));
            for k in 0..n {
                let kr = uint_at(b, s + k * ref_size, ref_size)? as usize;
                let vr = uint_at(b, s + (n + k) * ref_size, ref_size)? as usize;
                let Plist::Str(key) = read_object(b, offsets, ref_size, kr, depth + 1)? else { return None };
                d.push((key, read_object(b, offsets, ref_size, vr, depth + 1)?));
            }
            Plist::Dict(d)
        }
        _ => Plist::Other,
    })
}

/// The value of an XMP attribute (`name="value"`) or element (`<name>value</name>`).
fn xmp_value(x: &str, name: &str) -> Option<String> {
    let attr = format!("{name}=\"");
    if let Some(p) = x.find(&attr) {
        let s = &x[p + attr.len()..];
        return Some(s[..s.find('"')?].to_string());
    }
    let open = format!("<{name}>");
    let p = x.find(&open)?;
    let s = &x[p + open.len()..];
    Some(s[..s.find('<')?].trim().to_string())
}

/// What kind of table a dynamic HEIC has.
#[derive(Clone, Debug, PartialEq)]
pub enum Table {
    /// (picture index, sun altitude, sun azimuth).
    Solar(Vec<(usize, f64, f64)>),
    /// (picture index, minutes after midnight).
    Time(Vec<(usize, u32)>),
}

/// The table in an XMP packet.
pub fn table(xmp: &str) -> Option<Table> {
    let b64 = |s: String| base64::engine::general_purpose::STANDARD.decode(s.split_whitespace().collect::<String>()).ok();
    if let Some(p) = xmp_value(xmp, "apple_desktop:solar").and_then(b64).and_then(|b| bplist(&b)) {
        let Some(Plist::Array(items)) = p.get("si") else { return None };
        let rows = items.iter().filter_map(|it| Some((it.get("i")?.num()? as usize, it.get("a")?.num()?, it.get("z")?.num()?))).collect::<Vec<_>>();
        return (!rows.is_empty()).then_some(Table::Solar(rows));
    }
    if let Some(p) = xmp_value(xmp, "apple_desktop:h24").and_then(b64).and_then(|b| bplist(&b)) {
        let Some(Plist::Array(items)) = p.get("ti") else { return None };
        let rows = items
            .iter()
            .filter_map(|it| {
                let t = it.get("t")?.num()?;
                Some((it.get("i")?.num()? as usize, ((t.rem_euclid(1.0)) * 1440.0).round() as u32 % 1440))
            })
            .collect::<Vec<_>>();
        return (!rows.is_empty()).then_some(Table::Time(rows));
    }
    None
}

/// The set a table describes, with picture `i` written as `frame-<i>.jpg` in `folder`.
pub fn set_of(table: &Table, folder: &Path) -> Set {
    let file = |i: usize| folder.join(format!("frame-{i:02}.jpg"));
    let frames = match table {
        Table::Solar(rows) => rows.iter().map(|(i, alt, az)| Frame { file: file(*i), at: At::Sun { alt: *alt, az: *az } }).collect(),
        Table::Time(rows) => rows.iter().map(|(i, m)| Frame { file: file(*i), at: At::Time(*m) }).collect(),
    };
    Set { frames, blend: true }
}

/// Imports a dynamic HEIC into `folder`: writes each picture as a JPEG (at
/// most 3840 px on its long side) and `dynamic.json`. Needs COM. Says why
/// when it can't: no table, or Windows can't decode the pictures.
pub fn import(heic: &Path, folder: &Path) -> Result<Set, String> {
    let bytes = std::fs::read(heic).map_err(|e| e.to_string())?;
    let x = xmp(&bytes).ok_or("this picture has no dynamic table (no XMP)")?;
    let t = table(&x).ok_or("this picture's XMP has no sun or time table")?;
    let n = nightsky_win::wall_io::frame_count(heic).ok_or("Windows can't open this picture: it needs the HEIF and HEVC Video Extensions")?;
    let set = set_of(&t, folder);
    let most = match &t {
        Table::Solar(r) => r.iter().map(|x| x.0).max(),
        Table::Time(r) => r.iter().map(|x| x.0).max(),
    }
    .unwrap_or(0);
    if most as u32 >= n {
        return Err(format!("the table names picture {most}, but Windows sees only {n}"));
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let mut done = std::collections::HashSet::new();
    for f in &set.frames {
        if !done.insert(f.file.clone()) {
            continue;
        }
        let i: u32 = f.file.file_stem().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix("frame-")).and_then(|s| s.parse().ok()).unwrap_or(0);
        let (px, w, h) = nightsky_win::wall_io::decode_frame(heic, i, 3840).ok_or_else(|| format!("picture {i} won't decode"))?;
        nightsky_win::wall_io::save_jpg(&f.file, &px, w, h, 0.92).map_err(|e| e.to_string())?;
    }
    let json = super::dynamic::to_json(&set, folder);
    std::fs::write(folder.join("dynamic.json"), serde_json::to_string_pretty(&json).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(set)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A tiny bplist writer for tests: dicts of string keys, arrays, ints, reals.
    pub fn write_bplist(v: &Plist) -> Vec<u8> {
        let mut objs: Vec<Vec<u8>> = Vec::new();
        fn add(v: &Plist, objs: &mut Vec<Vec<u8>>) -> usize {
            let idx = objs.len();
            objs.push(Vec::new());
            let body = match v {
                Plist::Int(i) => {
                    let mut b = vec![0x13];
                    b.extend_from_slice(&i.to_be_bytes());
                    b
                }
                Plist::Real(r) => {
                    let mut b = vec![0x23];
                    b.extend_from_slice(&r.to_bits().to_be_bytes());
                    b
                }
                Plist::Str(s) => {
                    let mut b = if s.len() < 15 { vec![0x50 | s.len() as u8] } else { vec![0x5F, 0x10, s.len() as u8] };
                    b.extend_from_slice(s.as_bytes());
                    b
                }
                Plist::Array(a) => {
                    let refs: Vec<usize> = a.iter().map(|x| add(x, objs)).collect();
                    let mut b = if refs.len() < 15 { vec![0xA0 | refs.len() as u8] } else { vec![0xAF, 0x10, refs.len() as u8] };
                    b.extend(refs.iter().map(|r| *r as u8));
                    b
                }
                Plist::Dict(d) => {
                    let ks: Vec<usize> = d.iter().map(|(k, _)| add(&Plist::Str(k.clone()), objs)).collect();
                    let vs: Vec<usize> = d.iter().map(|(_, v)| add(v, objs)).collect();
                    let mut b = vec![0xD0 | d.len() as u8];
                    b.extend(ks.iter().map(|r| *r as u8));
                    b.extend(vs.iter().map(|r| *r as u8));
                    b
                }
                _ => vec![0x00],
            };
            objs[idx] = body;
            idx
        }
        add(v, &mut objs);
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for o in &objs {
            offsets.push(out.len() as u16);
            out.extend_from_slice(o);
        }
        let table = out.len();
        for o in &offsets {
            out.extend_from_slice(&o.to_be_bytes());
        }
        let mut trailer = vec![0u8; 6];
        trailer.push(2); // offset size
        trailer.push(1); // ref size
        trailer.extend_from_slice(&(objs.len() as u64).to_be_bytes());
        trailer.extend_from_slice(&0u64.to_be_bytes());
        trailer.extend_from_slice(&(table as u64).to_be_bytes());
        out.extend_from_slice(&trailer);
        out
    }

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }

    /// A minimal HEIF with one XMP item, as macOS writes them (iinf v0,
    /// infe v2, iloc v1 with 4-byte offsets and lengths).
    pub fn heif_with_xmp(xmp: &str) -> Vec<u8> {
        let mut infe = vec![2, 0, 0, 0];
        infe.extend_from_slice(&7u16.to_be_bytes());
        infe.extend_from_slice(&0u16.to_be_bytes());
        infe.extend_from_slice(b"mime");
        infe.extend_from_slice(b"XMP\0application/rdf+xml\0");
        let mut iinf = vec![0, 0, 0, 0];
        iinf.extend_from_slice(&1u16.to_be_bytes());
        iinf.extend(bx(b"infe", &infe));
        let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
        // iloc's offset is known only once everything before mdat is laid out.
        let build = |offset: u32| {
            let mut iloc = vec![1, 0, 0, 0, 0x44, 0x00];
            iloc.extend_from_slice(&1u16.to_be_bytes());
            iloc.extend_from_slice(&7u16.to_be_bytes());
            iloc.extend_from_slice(&0u16.to_be_bytes()); // construction method
            iloc.extend_from_slice(&0u16.to_be_bytes()); // data ref
            iloc.extend_from_slice(&1u16.to_be_bytes()); // one extent
            iloc.extend_from_slice(&offset.to_be_bytes());
            iloc.extend_from_slice(&(xmp.len() as u32).to_be_bytes());
            let mut meta = vec![0, 0, 0, 0];
            meta.extend(bx(b"hdlr", &[0u8; 24]));
            meta.extend(bx(b"iinf", &iinf));
            meta.extend(bx(b"iloc", &iloc));
            let mut f = ftyp.clone();
            f.extend(bx(b"meta", &meta));
            f
        };
        let head = build(0);
        let offset = (head.len() + 8) as u32;
        let mut f = build(offset);
        f.extend(bx(b"mdat", xmp.as_bytes()));
        f
    }

    fn solar_xmp() -> String {
        let row = |i: i64, a: f64, z: f64| Plist::Dict(vec![("a".into(), Plist::Real(a)), ("i".into(), Plist::Int(i)), ("z".into(), Plist::Real(z))]);
        let p = Plist::Dict(vec![("si".into(), Plist::Array(vec![row(0, -10.5, 80.0), row(1, 45.0, 180.0), row(2, 3.0, 275.0)]))]);
        let b64 = base64::engine::general_purpose::STANDARD.encode(write_bplist(&p));
        format!(r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF><rdf:Description xmlns:apple_desktop="http://ns.apple.com/namespace/1.0/" apple_desktop:solar="{b64}"/></rdf:RDF></x:xmpmeta>"#)
    }

    #[test]
    fn finds_the_xmp_in_a_heif() {
        let x = solar_xmp();
        let f = heif_with_xmp(&x);
        assert_eq!(xmp(&f).as_deref(), Some(x.as_str()));
        assert_eq!(xmp(b"not a heif"), None);
    }

    #[test]
    fn reads_a_solar_table() {
        let t = table(&solar_xmp()).unwrap();
        let Table::Solar(rows) = &t else { panic!() };
        assert_eq!(rows, &vec![(0, -10.5, 80.0), (1, 45.0, 180.0), (2, 3.0, 275.0)]);
        let s = set_of(&t, Path::new("/sets/x"));
        assert_eq!(s.frames.len(), 3);
        assert_eq!(s.frames[1].file, Path::new("/sets/x").join("frame-01.jpg"));
    }

    #[test]
    fn reads_a_time_table_as_an_element() {
        let row = |i: i64, t: f64| Plist::Dict(vec![("i".into(), Plist::Int(i)), ("t".into(), Plist::Real(t))]);
        let p = Plist::Dict(vec![("ti".into(), Plist::Array(vec![row(0, 0.25), row(1, 0.75)]))]);
        let b64 = base64::engine::general_purpose::STANDARD.encode(write_bplist(&p));
        let x = format!("<rdf:Description><apple_desktop:h24>{b64}</apple_desktop:h24></rdf:Description>");
        assert_eq!(table(&x), Some(Table::Time(vec![(0, 360), (1, 1080)])));
    }

    #[test]
    fn broken_plists_and_boxes_are_refused_not_panicked() {
        assert_eq!(bplist(b"bplist00"), None);
        let mut junk = b"bplist00".to_vec();
        junk.extend(vec![0xFFu8; 64]);
        assert_eq!(bplist(&junk), None);
        let mut f = heif_with_xmp("x");
        f.truncate(f.len() / 2);
        assert_eq!(xmp(&f), None);
        assert_eq!(table("<nothing/>"), None);
    }
}
