//! Apple's property lists: their binary format (`bplist00`) read as the
//! XML one and written back.
//!
//! The XML is what `plutil -convert xml1` writes. What XML has no way to
//! say as Apple writes it is still kept, so opening and saving a file
//! changes nothing but what was edited: a control character in a string (as
//! `&#x1;`), a key there twice, a date's fraction of a second. That one is
//! an attribute, `<date fraction="0.25">…`, which Apple's parser passes
//! over; it refuses a fraction in the date itself.

use std::collections::HashMap;

use base64::Engine;

use crate::dom::{self, Doc, Kind};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// In the file's order; a key may be there twice.
    Dict(Vec<(String, Value)>),
    Array(Vec<Value>),
    String(String),
    /// From `i64::MIN` to `u64::MAX`.
    Integer(i128),
    Real(f64),
    Bool(bool),
    /// Seconds since 2001 began, UTC.
    Date(f64),
    Data(Vec<u8>),
    /// A keyed archive's reference to another of its objects.
    Uid(u64),
}

/// How the binary format begins.
pub const MAGIC: &[u8] = b"bplist00";

/// The key that stands for a [`Value::Uid`] in XML, as Apple writes it.
const UID_KEY: &str = "CF$UID";
/// A `date`'s attribute for the part of a second its text can't say.
const FRACTION: &str = "fraction";

/// Deeper than any real file nests: a file made to overflow the stack.
pub const MAX_DEPTH: usize = 256;
/// Objects can be shared, so a small file can say an enormous one: this
/// much of it (objects and bytes) is read.
const MAX_SIZE: usize = 256 << 20;

/// The binary format, as an encoding of its XML text.
pub static BINARY: oxide_text::BinaryFormat = oxide_text::BinaryFormat {
    name: "Binary property list",
    magic: MAGIC,
    extensions: crate::PLISTS,
    decode: |bytes| to_xml(&from_binary(bytes)?),
    encode: |text| Ok(to_binary(&from_xml(text)?)),
};

// ── Binary: reading ─────────────────────────────────────────────────────

struct Reader<'a> {
    data: &'a [u8],
    /// Where the objects end (the offset table begins).
    end: usize,
    offsets: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    count: usize,
    size: usize,
}

fn big_endian(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, b| n << 8 | *b as u64)
}

/// The value in binary property list `data`.
pub fn from_binary(data: &[u8]) -> Result<Value, String> {
    let cut = || "the property list is cut short".to_string();
    if !data.starts_with(MAGIC) {
        return Err("not a binary property list".into());
    }
    let trailer = data
        .len()
        .checked_sub(32)
        .filter(|at| *at >= MAGIC.len())
        .ok_or_else(cut)?;
    let t = &data[trailer..];
    let (offset_size, ref_size) = (t[6] as usize, t[7] as usize);
    let number = |at: usize| usize::try_from(big_endian(&t[at..at + 8])).map_err(|_| cut());
    let (count, top, end) = (number(8)?, number(16)?, number(24)?);
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
        return Err("its trailer is broken".into());
    }
    let offsets = count
        .checked_mul(offset_size)
        .and_then(|n| end.checked_add(n))
        .filter(|e| *e <= trailer)
        .map(|e| &data[end..e])
        .ok_or_else(cut)?;
    let mut r = Reader {
        data,
        end,
        offsets,
        offset_size,
        ref_size,
        count,
        size: 0,
    };
    r.object(top, 0)
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, at: usize, n: usize) -> Result<&'a [u8], String> {
        // An object costs more than its bytes to hold.
        self.size += n + 32;
        if self.size > MAX_SIZE {
            return Err("it's too large to show".into());
        }
        at.checked_add(n)
            .filter(|e| *e <= self.end)
            .map(|e| &self.data[at..e])
            .ok_or_else(|| "the property list is cut short".into())
    }

    /// A length in an object's first byte, or after it when it's 15 or
    /// more: the length, and where what it counts starts.
    fn length(&mut self, at: usize) -> Result<(usize, usize), String> {
        let low = (self.bytes(at, 1)?[0] & 15) as usize;
        if low < 15 {
            return Ok((low, at + 1));
        }
        let marker = self.bytes(at + 1, 1)?[0];
        if marker >> 4 != 1 || marker & 15 > 3 {
            return Err("a length in it is broken".into());
        }
        let n = 1 << (marker & 15);
        let len = big_endian(self.bytes(at + 2, n)?);
        let len = usize::try_from(len).map_err(|_| "a length in it is broken")?;
        Ok((len, at + 2 + n))
    }

    fn refs(&mut self, at: usize, n: usize) -> Result<Vec<usize>, String> {
        let size = self.ref_size;
        let len = n.checked_mul(size).ok_or("a length in it is broken")?;
        Ok(self
            .bytes(at, len)?
            .chunks_exact(size)
            .map(|c| big_endian(c) as usize)
            .collect())
    }

    fn object(&mut self, id: usize, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("it's nested too deep".into());
        }
        if id >= self.count {
            return Err("it refers to something that isn't there".into());
        }
        let o = id * self.offset_size;
        let at = big_endian(&self.offsets[o..o + self.offset_size]) as usize;
        let marker = self.bytes(at, 1)?[0];
        let low = marker & 15;
        Ok(match marker >> 4 {
            0 if low == 8 => Value::Bool(false),
            0 if low == 9 => Value::Bool(true),
            // One, two and four bytes are unsigned, eight signed; sixteen
            // are for what's over that.
            1 if low <= 4 => {
                let b = self.bytes(at + 1, 1 << low)?;
                Value::Integer(match b.len() {
                    8 => big_endian(b) as i64 as i128,
                    16 if b[..8] == [0; 8] => big_endian(&b[8..]) as i128,
                    16 => return Err("it has a number too large for XML".into()),
                    _ => big_endian(b) as i128,
                })
            }
            2 if low == 2 => {
                Value::Real(f32::from_bits(big_endian(self.bytes(at + 1, 4)?) as u32) as f64)
            }
            2 if low == 3 => Value::Real(f64::from_bits(big_endian(self.bytes(at + 1, 8)?))),
            3 if low == 3 => Value::Date(f64::from_bits(big_endian(self.bytes(at + 1, 8)?))),
            4 => {
                let (n, at) = self.length(at)?;
                Value::Data(self.bytes(at, n)?.to_vec())
            }
            5 => {
                let (n, at) = self.length(at)?;
                let b = self.bytes(at, n)?;
                if !b.is_ascii() {
                    return Err("a string in it isn't valid".into());
                }
                Value::String(b.iter().map(|b| *b as char).collect())
            }
            6 => {
                let (n, at) = self.length(at)?;
                let n = n.checked_mul(2).ok_or("a length in it is broken")?;
                let units: Vec<u16> = self
                    .bytes(at, n)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                Value::String(String::from_utf16(&units).map_err(|_| "a string in it isn't valid")?)
            }
            8 if low < 8 => Value::Uid(big_endian(self.bytes(at + 1, low as usize + 1)?)),
            10 => {
                let (n, at) = self.length(at)?;
                let items = self.refs(at, n)?;
                Value::Array(
                    items
                        .into_iter()
                        .map(|i| self.object(i, depth + 1))
                        .collect::<Result<_, _>>()?,
                )
            }
            13 => {
                let (n, at) = self.length(at)?;
                let keys = self.refs(at, n)?;
                let values = self.refs(at + n * self.ref_size, n)?;
                let mut out = Vec::with_capacity(n);
                for (k, v) in keys.into_iter().zip(values) {
                    let Value::String(key) = self.object(k, depth + 1)? else {
                        return Err("a key in it isn't a string".into());
                    };
                    out.push((key, self.object(v, depth + 1)?));
                }
                Value::Dict(out)
            }
            _ => return Err("it holds a kind of value XML has no name for".into()),
        })
    }
}

// ── Binary: writing ─────────────────────────────────────────────────────

/// What's written once however often it's there, as Apple's writer does.
#[derive(PartialEq, Eq, Hash)]
enum Shared {
    String(String),
    Integer(i128),
    Real(u64),
    Date(u64),
    Data(Vec<u8>),
}

#[derive(Default)]
struct Writer<'a> {
    /// The objects in the file's order, and what containers hold.
    objects: Vec<(&'a Value, Vec<usize>)>,
    shared: HashMap<Shared, usize>,
    /// Keys as values, to be objects like any other.
    keys: &'a [Value],
}

/// The dictionaries' keys in the order [`Writer::add`] meets them.
fn keys(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Dict(d) => {
            out.extend(d.iter().map(|(k, _)| Value::String(k.clone())));
            d.iter().for_each(|(_, v)| keys(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

impl<'a> Writer<'a> {
    fn add(&mut self, v: &'a Value) -> usize {
        let shared = match v {
            Value::String(s) => Some(Shared::String(s.clone())),
            Value::Integer(n) => Some(Shared::Integer(*n)),
            Value::Real(r) => Some(Shared::Real(r.to_bits())),
            Value::Date(d) => Some(Shared::Date(d.to_bits())),
            Value::Data(d) => Some(Shared::Data(d.clone())),
            _ => None,
        };
        let id = self.objects.len();
        if let Some(s) = shared {
            if let Some(id) = self.shared.get(&s) {
                return *id;
            }
            self.shared.insert(s, id);
        }
        self.objects.push((v, Vec::new()));
        let refs = match v {
            Value::Dict(d) => {
                let (own, rest) = self.keys.split_at(d.len());
                self.keys = rest;
                let mut refs: Vec<usize> = own.iter().map(|k| self.add(k)).collect();
                refs.extend(d.iter().map(|(_, v)| self.add(v)).collect::<Vec<_>>());
                refs
            }
            Value::Array(a) => a.iter().map(|v| self.add(v)).collect(),
            _ => return id,
        };
        self.objects[id].1 = refs;
        id
    }
}

/// The fewest of 1, 2, 4 and 8 bytes that hold `n`, as a power of two.
fn width(n: u64) -> u32 {
    match n {
        0..=0xff => 0,
        0x100..=0xffff => 1,
        0x1_0000..=0xffff_ffff => 2,
        _ => 3,
    }
}

fn put(out: &mut Vec<u8>, n: u64, size: usize) {
    out.extend(&n.to_be_bytes()[8 - size..]);
}

fn put_integer(out: &mut Vec<u8>, n: i128) {
    match u64::try_from(n) {
        Ok(n) if n <= i64::MAX as u64 => {
            let w = width(n);
            out.push(0x10 | w as u8);
            put(out, n, 1 << w);
        }
        Ok(n) => {
            out.push(0x14);
            out.extend((n as u128).to_be_bytes());
        }
        Err(_) => {
            out.push(0x13);
            out.extend((n as i64).to_be_bytes());
        }
    }
}

fn put_length(out: &mut Vec<u8>, kind: u8, n: usize) {
    if n < 15 {
        out.push(kind << 4 | n as u8);
    } else {
        out.push(kind << 4 | 15);
        put_integer(out, n as i128);
    }
}

/// `value` as a binary property list.
pub fn to_binary(value: &Value) -> Vec<u8> {
    let mut all_keys = Vec::new();
    keys(value, &mut all_keys);
    let mut w = Writer {
        keys: &all_keys,
        ..Default::default()
    };
    w.add(value);
    let ref_size = 1 << width(w.objects.len() as u64);
    let mut out = MAGIC.to_vec();
    let mut offsets = Vec::with_capacity(w.objects.len());
    for (v, refs) in &w.objects {
        offsets.push(out.len() as u64);
        match v {
            Value::Bool(b) => out.push(8 + *b as u8),
            Value::Integer(n) => put_integer(&mut out, *n),
            Value::Real(r) => {
                out.push(0x23);
                out.extend(r.to_be_bytes());
            }
            Value::Date(d) => {
                out.push(0x33);
                out.extend(d.to_be_bytes());
            }
            Value::Data(d) => {
                put_length(&mut out, 4, d.len());
                out.extend(d);
            }
            Value::String(s) if s.is_ascii() => {
                put_length(&mut out, 5, s.len());
                out.extend(s.as_bytes());
            }
            Value::String(s) => {
                let units: Vec<u16> = s.encode_utf16().collect();
                put_length(&mut out, 6, units.len());
                out.extend(units.into_iter().flat_map(u16::to_be_bytes));
            }
            Value::Uid(n) => {
                let size = 1 << width(*n);
                out.push(0x80 | (size as u8 - 1));
                put(&mut out, *n, size);
            }
            Value::Array(a) => put_length(&mut out, 10, a.len()),
            Value::Dict(d) => put_length(&mut out, 13, d.len()),
        }
        for r in refs {
            put(&mut out, *r as u64, ref_size);
        }
    }
    let table = out.len() as u64;
    let offset_size = 1 << width(table);
    for o in &offsets {
        put(&mut out, *o, offset_size);
    }
    out.extend([0; 6]);
    out.extend([offset_size as u8, ref_size as u8]);
    for n in [offsets.len() as u64, 0, table] {
        put(&mut out, n, 8);
    }
    out
}

// ── Dates ───────────────────────────────────────────────────────────────

/// Days from 1970 to 2001.
const EPOCH_DAYS: i64 = 11_323;

/// `2026-12-21T10:00:00Z`, to the second (see [`fraction`]); `None` for what
/// a four-digit year can't say.
pub fn date_text(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds.abs() > 1e12 {
        return None;
    }
    let whole = seconds.floor();
    let (days, s) = (
        (whole as i64).div_euclid(86_400) + EPOCH_DAYS,
        (whole as i64).rem_euclid(86_400),
    );
    // The civil calendar from a count of days (Howard Hinnant's).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    if !(0..=9999).contains(&y) {
        return None;
    }
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    ))
}

/// What of a second [`date_text`] leaves out, as its attribute has it.
fn fraction(seconds: f64) -> Option<String> {
    let f = seconds - seconds.floor();
    (f != 0.0).then(|| f.to_string())
}

/// [`date_text`] read back.
pub fn parse_date(text: &str) -> Option<f64> {
    let t = text.trim().strip_suffix('Z')?;
    let (date, time) = t.split_once('T')?;
    let digits = |s: &str, n: usize| -> Option<i64> {
        (s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let mut p = date.split('-');
    let (y, m, d) = (
        digits(p.next()?, 4)?,
        digits(p.next()?, 2)?,
        digits(p.next()?, 2)?,
    );
    let mut q = time.splitn(3, ':');
    let (h, min) = (digits(q.next()?, 2)?, digits(q.next()?, 2)?);
    let s = q.next()?;
    let s = digits(s, 2)?;
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let month_days = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if p.next().is_some() || !(1..=month_days).contains(&d) || h > 23 || min > 59 || s > 59 {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(((days - EPOCH_DAYS) * 86_400 + h * 3600 + min * 60 + s) as f64)
}

// ── XML: writing ────────────────────────────────────────────────────────

/// Text between tags. A carriage return and the control characters are
/// written as numbers, so they come back as they were.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' => out.push(c),
            c if (c as u32) < 0x20 => out.push_str(&format!("&#x{:X};", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// A number as its tag holds it, as Apple writes the ones that aren't.
pub fn real_text(r: f64) -> String {
    if r.is_nan() {
        "nan".into()
    } else if r.is_infinite() {
        if r > 0.0 { "+infinity" } else { "-infinity" }.into()
    } else {
        r.to_string()
    }
}

pub const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n";

/// `value` as an XML property list, laid out as Apple's tools do.
pub fn to_xml(value: &Value) -> Result<String, String> {
    let mut out = HEADER.to_string();
    write(value, "", "\t", &mut out)?;
    out.push_str("</plist>\n");
    Ok(out)
}

/// `value`'s lines, each starting with `indent`, `unit` more inside.
pub fn write(value: &Value, indent: &str, unit: &str, out: &mut String) -> Result<(), String> {
    let inner = format!("{indent}{unit}");
    let line = |out: &mut String, tag: &str, text: &str| {
        out.push_str(&format!("{indent}<{tag}>{text}</{tag}>\n"));
    };
    match value {
        Value::Dict(d) if d.is_empty() => out.push_str(&format!("{indent}<dict/>\n")),
        Value::Dict(d) => {
            out.push_str(&format!("{indent}<dict>\n"));
            for (k, v) in d {
                out.push_str(&format!("{inner}<key>{}</key>\n", escape(k)));
                write(v, &inner, unit, out)?;
            }
            out.push_str(&format!("{indent}</dict>\n"));
        }
        Value::Array(a) if a.is_empty() => out.push_str(&format!("{indent}<array/>\n")),
        Value::Array(a) => {
            out.push_str(&format!("{indent}<array>\n"));
            for v in a {
                write(v, &inner, unit, out)?;
            }
            out.push_str(&format!("{indent}</array>\n"));
        }
        Value::String(s) => line(out, "string", &escape(s)),
        Value::Integer(n) => line(out, "integer", &n.to_string()),
        Value::Real(r) => line(out, "real", &real_text(*r)),
        Value::Bool(b) => out.push_str(&format!("{indent}<{b}/>\n")),
        Value::Date(d) => {
            let text = date_text(*d).ok_or("it has a date outside the years 0 to 9999")?;
            let attr = fraction(*d).map_or(String::new(), |f| format!(" {FRACTION}=\"{f}\""));
            out.push_str(&format!("{indent}<date{attr}>{text}</date>\n"));
        }
        Value::Data(d) => {
            out.push_str(&format!("{indent}<data>\n"));
            let text = base64::engine::general_purpose::STANDARD.encode(d);
            // Lines of 76 with the indent's tabs counted as 8, at least
            // a few characters each, as Apple's.
            let wide = 76usize.saturating_sub(indent.matches('\t').count() * 8);
            for l in text.as_bytes().chunks(wide.max(16) / 4 * 4) {
                out.push_str(indent);
                out.extend(l.iter().map(|b| *b as char));
                out.push('\n');
            }
            out.push_str(&format!("{indent}</data>\n"));
        }
        Value::Uid(n) => write(
            &Value::Dict(vec![(UID_KEY.into(), Value::Integer(*n as i128))]),
            indent,
            unit,
            out,
        )?,
    }
    Ok(())
}

// ── XML: reading ────────────────────────────────────────────────────────

/// The text inside an element, entities and CDATA read; an element in it
/// is an error.
pub fn text_of(doc: &Doc, text: &str, n: usize) -> Result<String, String> {
    let mut out = String::new();
    for &c in &doc.nodes[n].children {
        let node = &doc.nodes[c];
        match node.kind {
            Kind::Text => out.push_str(&dom::unescape(&text[node.start.clone()])),
            Kind::CData => {
                let s = &text[node.start.clone()];
                let s = s.strip_prefix("<![CDATA[").unwrap_or(s);
                out.push_str(s.strip_suffix("]]>").unwrap_or(s));
            }
            Kind::Element => {
                return Err(format!(
                    "'{}' can't be inside '{}'",
                    node.name, doc.nodes[n].name
                ));
            }
            _ => {}
        }
    }
    Ok(out)
}

pub fn parse_integer(text: &str) -> Option<i128> {
    let t = text.trim();
    let (sign, digits) = match t.strip_prefix('-') {
        Some(d) => (-1, d),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let n = match digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        Some(h) if h.bytes().all(|b| b.is_ascii_hexdigit()) => i128::from_str_radix(h, 16).ok()?,
        None if digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse().ok()?,
        _ => return None,
    } * sign;
    (i64::MIN as i128..=u64::MAX as i128)
        .contains(&n)
        .then_some(n)
}

pub fn parse_real(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

/// Base64 with any white space in it.
pub fn parse_data(text: &str) -> Option<Vec<u8>> {
    let packed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(packed)
        .ok()
}

/// The value element `n` holds (a `dict`, a `string`…).
pub fn value_of(doc: &Doc, text: &str, n: usize, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err("it's nested too deep".into());
    }
    let name = doc.nodes[n].name.as_str();
    let plain = || text_of(doc, text, n);
    let bad = |what: &str, s: &str| {
        let s: String = s.trim().chars().take(40).collect();
        format!("'{s}' isn't {what}")
    };
    let container = |n: usize| -> Result<(), String> {
        for &c in &doc.nodes[n].children {
            let node = &doc.nodes[c];
            if matches!(node.kind, Kind::Text | Kind::CData)
                && !text[node.start.clone()].trim().is_empty()
            {
                return Err(format!(
                    "There's text inside '{name}' that isn't in a value"
                ));
            }
        }
        Ok(())
    };
    Ok(match name {
        "string" => Value::String(plain()?),
        "integer" => {
            let s = plain()?;
            Value::Integer(parse_integer(&s).ok_or_else(|| bad("a whole number", &s))?)
        }
        "real" => {
            let s = plain()?;
            Value::Real(parse_real(&s).ok_or_else(|| bad("a number", &s))?)
        }
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "date" => {
            let s = plain()?;
            let whole =
                parse_date(&s).ok_or_else(|| bad("a date like 2026-01-31T09:00:00Z", &s))?;
            let part = doc.nodes[n]
                .attr(FRACTION)
                .and_then(|a| a.value.parse::<f64>().ok())
                .filter(|f| (0.0..1.0).contains(f));
            Value::Date(whole + part.unwrap_or(0.0))
        }
        "data" => Value::Data(parse_data(&plain()?).ok_or("A 'data' isn't valid Base64")?),
        "array" => {
            container(n)?;
            Value::Array(
                doc.elements(n)
                    .map(|c| value_of(doc, text, c, depth + 1))
                    .collect::<Result<_, _>>()?,
            )
        }
        "dict" => {
            container(n)?;
            let mut out = Vec::new();
            let mut items = doc.elements(n);
            while let Some(k) = items.next() {
                if doc.nodes[k].name != "key" {
                    return Err(format!(
                        "A '{}' in a 'dict' has no 'key' before it",
                        doc.nodes[k].name
                    ));
                }
                let key = text_of(doc, text, k)?;
                let v = items
                    .next()
                    .filter(|v| doc.nodes[*v].name != "key")
                    .ok_or_else(|| format!("The key '{key}' has no value"))?;
                out.push((key, value_of(doc, text, v, depth + 1)?));
            }
            match &out[..] {
                [(k, Value::Integer(n))] if k == UID_KEY && (0..=u64::MAX as i128).contains(n) => {
                    Value::Uid(*n as u64)
                }
                _ => Value::Dict(out),
            }
        }
        other => return Err(format!("'{other}' isn't a kind of value")),
    })
}

/// The `plist` element's one value, in a document with nothing wrong in it.
pub fn root(doc: &Doc, text: &str) -> Result<usize, String> {
    if let Some((r, why)) = doc.errors.first() {
        let line = text[..r.start].matches('\n').count() + 1;
        return Err(format!("{why} (line {line})"));
    }
    let root = doc
        .root()
        .filter(|r| doc.nodes[*r].name == "plist")
        .ok_or("It isn't an XML property list")?;
    let mut values = doc.elements(root);
    let value = values.next().ok_or("The property list is empty")?;
    if values.next().is_some() {
        return Err("A property list holds one value".into());
    }
    Ok(value)
}

/// The value in XML property list `text`.
pub fn from_xml(text: &str) -> Result<Value, String> {
    let doc = dom::parse(text);
    value_of(&doc, text, root(&doc, text)?, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        Value::Dict(vec![
            ("Name".into(), Value::String("A & B <c>\r\u{1}é🙂".into())),
            ("Empty".into(), Value::String(String::new())),
            (
                "Numbers".into(),
                Value::Array(
                    [
                        0,
                        255,
                        256,
                        65_536,
                        1 << 32,
                        -1,
                        i64::MIN as i128,
                        u64::MAX as i128,
                    ]
                    .map(Value::Integer)
                    .to_vec(),
                ),
            ),
            (
                "Reals".into(),
                Value::Array(
                    [0.1, -0.0, 1.0, 1e300, 0.1f32 as f64, f64::INFINITY]
                        .map(Value::Real)
                        .to_vec(),
                ),
            ),
            ("On".into(), Value::Bool(true)),
            ("Off".into(), Value::Bool(false)),
            ("When".into(), Value::Date(788_000_000.123_456_7)),
            ("Before".into(), Value::Date(-1.5)),
            ("Bytes".into(), Value::Data((0..=255).collect())),
            ("None".into(), Value::Data(Vec::new())),
            ("Ref".into(), Value::Uid(70_000)),
            // A key there twice, as some files have.
            ("On".into(), Value::Bool(false)),
            (
                "Nested".into(),
                Value::Dict(vec![("Name".into(), Value::Array(vec![]))]),
            ),
            ("Nothing".into(), Value::Dict(vec![])),
        ])
    }

    /// Everything comes back as it was, through both formats.
    #[test]
    fn values_survive_binary_and_xml() {
        let v = sample();
        let binary = to_binary(&v);
        assert_eq!(from_binary(&binary).unwrap(), v);
        let xml = to_xml(&v).unwrap();
        assert_eq!(from_xml(&xml).unwrap(), v);
        // -0.0 == 0.0 above: its bits too.
        let nan = Value::Array(vec![Value::Real(-0.0), Value::Real(f64::NAN)]);
        let Value::Array(back) = from_xml(&to_xml(&nan).unwrap()).unwrap() else {
            panic!("an array");
        };
        assert!(matches!(back[0], Value::Real(r) if r.to_bits() == (-0.0f64).to_bits()));
        assert!(matches!(back[1], Value::Real(r) if r.is_nan()));
        // Many objects: references and offsets of more bytes.
        let many = Value::Array((0..70_000).map(Value::Integer).collect());
        assert_eq!(from_binary(&to_binary(&many)).unwrap(), many);
    }

    /// Files in the binary format read and write as text through
    /// `oxide_text`, where everything (the editor, diffs, search) does.
    #[test]
    fn binary_files_are_text_once_the_language_is_there() {
        use oxide_workbench::language::Language;
        crate::Xml.contributions();
        let bytes = to_binary(&sample());
        let (text, format) = oxide_text::decode(&bytes).unwrap();
        assert!(text.starts_with(HEADER));
        assert_eq!(format.encoding_label(), "Binary property list");
        assert!(format.indent.tabs);
        assert_eq!(oxide_text::encode(&text, &format), bytes);
        let xml = oxide_text::Encoding::Utf8.choices(std::path::Path::new("Info.plist"));
        assert_eq!(xml.last().unwrap().label(), "Binary property list");
    }

    #[test]
    fn xml_is_laid_out_as_apples() {
        let v = Value::Dict(vec![
            (
                "A".into(),
                Value::Array(vec![Value::Integer(1), Value::Bool(true)]),
            ),
            ("B".into(), Value::Data(vec![1, 2, 3])),
            ("C".into(), Value::Date(0.0)),
        ]);
        let want = "<dict>\n\t<key>A</key>\n\t<array>\n\t\t<integer>1</integer>\n\t\t<true/>\n\t</array>\n\t<key>B</key>\n\t<data>\n\tAQID\n\t</data>\n\t<key>C</key>\n\t<date>2001-01-01T00:00:00Z</date>\n</dict>\n</plist>\n";
        assert_eq!(to_xml(&v).unwrap(), format!("{HEADER}{want}"));
    }

    #[test]
    fn dates_go_there_and_back() {
        for (t, s) in [
            ("2001-01-01T00:00:00Z", 0.0),
            ("2000-02-29T23:59:59Z", -26_438_401.0),
            ("1970-01-01T00:00:00Z", -978_307_200.0),
            ("2026-12-21T10:20:30Z", 819_541_230.0),
        ] {
            assert_eq!(parse_date(t), Some(s), "{t}");
            assert_eq!(date_text(s).as_deref(), Some(t));
        }
        for bad in [
            "",
            "2026-02-30T00:00:00Z",
            "2026-01-01",
            "2026-13-01T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:00.5Z",
            "+026-01-01T00:00:00Z",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
        let part = to_xml(&Value::Date(819_541_230.25)).unwrap();
        assert!(part.contains("<date fraction=\"0.25\">2026-12-21T10:20:30Z</date>"));
        assert_eq!(from_xml(&part), Ok(Value::Date(819_541_230.25)));
        assert_eq!(date_text(f64::NAN), None);
        assert_eq!(date_text(1e12), None);
    }

    #[test]
    fn broken_xml_says_whats_wrong() {
        let why = |body: &str| from_xml(&format!("<plist>{body}</plist>")).unwrap_err();
        assert_eq!(why("<dict><key>a</key></dict>"), "The key 'a' has no value");
        assert_eq!(
            why("<dict><true/></dict>"),
            "A 'true' in a 'dict' has no 'key' before it"
        );
        assert_eq!(why("<integer>1.5</integer>"), "'1.5' isn't a whole number");
        assert_eq!(
            why("<array>x</array>"),
            "There's text inside 'array' that isn't in a value"
        );
        assert_eq!(why("<wat/>"), "'wat' isn't a kind of value");
        assert_eq!(why("<string>a"), "Element 'string' isn't closed (line 1)");
        assert_eq!(why(""), "The property list is empty");
        assert!(from_xml("<a/>").is_err());
        assert_eq!(parse_integer("0x1F"), Some(31));
        assert_eq!(parse_integer("-"), None);
        assert_eq!(parse_integer("--1"), None);
        assert_eq!(parse_integer("18446744073709551616"), None);
    }

    /// Broken binary files are errors: cut or changed anywhere, never a
    /// panic, a hang or a file that says far more than it holds.
    #[test]
    fn broken_binary_files_are_errors() {
        let whole = to_binary(&sample());
        for cut in 0..whole.len() {
            assert!(from_binary(&whole[..cut]).is_err(), "cut at {cut}");
        }
        for at in 0..whole.len() {
            for flip in [0x01, 0x80, 0xff] {
                let mut b = whole.clone();
                b[at] ^= flip;
                if let Ok(v) = from_binary(&b) {
                    let _ = to_xml(&v);
                }
            }
        }
        // An array holding itself.
        let mut own = to_binary(&Value::Array(vec![Value::Bool(true)]));
        own[9] = 0;
        assert_eq!(from_binary(&own).unwrap_err(), "it's nested too deep");
        // Each array the next one ten times over.
        let mut b = MAGIC.to_vec();
        for i in 0..30u8 {
            b.push(0xaa);
            b.extend([i + 1; 10]);
        }
        b.push(0x09);
        // Offsets of two bytes.
        let table = b.len() as u64;
        let mut at = 8u16;
        for _ in 0..31 {
            b.extend(at.to_be_bytes());
            at += 11;
        }
        b.extend([0, 0, 0, 0, 0, 0, 2, 1]);
        for n in [31, 0, table] {
            b.extend(n.to_be_bytes());
        }
        assert_eq!(from_binary(&b).unwrap_err(), "it's too large to show");
    }
}
