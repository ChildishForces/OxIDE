//! Apple icon files (`.icns`): one icon as pictures at several sizes, read
//! without the system, so they show the same everywhere.
//!
//! The file is a list of entries, each a four-letter type and its data:
//!
//! - **today's** (`ic04` to `ic14`, `icp4` to `icp6`, `icsb`…): PNG, JPEG
//!   2000 (OS X 10.5's), or ARGB in Apple's run-length packing;
//! - **Mac OS 8.5's and later** (`is32`, `il32`, `ih32`, `it32`): RGB in the
//!   same packing, the alpha in an entry of its own (`s8mk`…);
//! - **the classic ones** (`ICN#`, `icl4`, `icl8`…): 1, 4 or 8 bits a
//!   pixel in the system's palettes, with a 1-bit mask;
//! - **icons inside the icon** (its dark look, a template, a selected one):
//!   files of the same kind, their pictures listed under the look's name.
//!
//! The largest is shown first; the toolbar's menu picks another. Only the
//! picture shown is decoded.

use std::cell::Cell;
use std::rc::Rc;

use oxide_ui::kit::widgets::{Label, PopUpButton};
use oxide_ui::kit::{WidgetId, WidgetTree};

use super::{Picture, Source, bytes_text, column_host, header, zoom_buttons};

/// How an entry's pixels are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coding {
    /// PNG, JPEG 2000 or ARGB: whichever its first bytes say.
    Modern,
    /// Packed RGB, the alpha in the mask entry of this type.
    Rgb([u8; 4]),
    /// This many bits a pixel, its mask in the entry of this type (for 1
    /// bit, its own second half).
    Indexed(u32, [u8; 4]),
}

/// A picture of the file.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    /// Its look (`Dark`), when it's not the plain icon.
    look: Option<&'static str>,
    /// Pixels.
    pub width: u32,
    pub height: u32,
    /// Drawn at 2 pixels a point.
    retina: bool,
    coding: Coding,
    data: Vec<u8>,
    mask: Option<Vec<u8>>,
}

/// A picture's straight RGBA, its width and height.
pub(super) type Pixels = (Vec<u8>, u32, u32);

/// Width, height, whether it's a 2× picture and how it's stored, for an
/// entry's type; `None` for what isn't a picture (masks, the contents
/// table, a version, a name).
fn picture_type(kind: &[u8; 4]) -> Option<(u32, u32, bool, Coding)> {
    use Coding::{Indexed, Modern, Rgb};
    let square = |n, retina, coding| Some((n, n, retina, coding));
    match kind {
        b"icp4" | b"ic04" => square(16, false, Modern),
        b"icp5" | b"ic05" => square(32, false, Modern),
        b"icp6" => square(64, false, Modern),
        b"ic07" => square(128, false, Modern),
        b"ic08" => square(256, false, Modern),
        b"ic09" => square(512, false, Modern),
        b"ic10" => square(1024, true, Modern),
        b"ic11" => square(32, true, Modern),
        b"ic12" => square(64, true, Modern),
        b"ic13" => square(256, true, Modern),
        b"ic14" => square(512, true, Modern),
        b"icsb" => square(18, false, Modern),
        b"icsB" => square(36, true, Modern),
        b"sb24" => square(24, false, Modern),
        b"SB24" => square(48, true, Modern),
        b"is32" => square(16, false, Rgb(*b"s8mk")),
        b"il32" => square(32, false, Rgb(*b"l8mk")),
        b"ih32" => square(48, false, Rgb(*b"h8mk")),
        b"it32" => square(128, false, Rgb(*b"t8mk")),
        b"icm#" => Some((16, 12, false, Indexed(1, *b"icm#"))),
        b"icm4" => Some((16, 12, false, Indexed(4, *b"icm#"))),
        b"icm8" => Some((16, 12, false, Indexed(8, *b"icm#"))),
        b"ics#" => square(16, false, Indexed(1, *b"ics#")),
        b"ics4" => square(16, false, Indexed(4, *b"ics#")),
        b"ics8" => square(16, false, Indexed(8, *b"ics#")),
        // `ICON` has no mask at all.
        b"ICON" => square(32, false, Indexed(1, *b"ICON")),
        b"ICN#" => square(32, false, Indexed(1, *b"ICN#")),
        b"icl4" => square(32, false, Indexed(4, *b"ICN#")),
        b"icl8" => square(32, false, Indexed(8, *b"ICN#")),
        b"ich#" => square(48, false, Indexed(1, *b"ich#")),
        b"ich4" => square(48, false, Indexed(4, *b"ich#")),
        b"ich8" => square(48, false, Indexed(8, *b"ich#")),
        _ => None,
    }
}

/// The look an entry holding a whole icon of its own is for.
fn nested(kind: &[u8; 4]) -> Option<&'static str> {
    match kind {
        [0xfd, 0xd9, 0x2f, 0xa8] => Some("Dark"),
        b"sbtp" => Some("Template"),
        b"slct" => Some("Selected"),
        _ => None,
    }
}

/// Whether bytes start as an icon file's.
pub(super) fn is_icns(data: &[u8]) -> bool {
    data.starts_with(b"icns")
}

/// Entries' types and data. A file cut short gives what's whole in it.
fn raw_entries(mut data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while let Some((head, _)) = data.split_first_chunk::<8>() {
        let kind = [head[0], head[1], head[2], head[3]];
        let len = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(body) = data.get(8..len) else {
            break;
        };
        out.push((kind, body));
        data = &data[len..];
    }
    out
}

fn collect(body: &[u8], look: Option<&'static str>, out: &mut Vec<Entry>) {
    let raw = raw_entries(body);
    for (kind, data) in &raw {
        if look.is_none()
            && let Some(name) = nested(kind)
        {
            // Written with or without the file header of its own.
            let inner = if is_icns(data) {
                data.get(8..).unwrap_or_default()
            } else {
                data
            };
            collect(inner, Some(name), out);
            continue;
        }
        let Some((width, height, retina, coding)) = picture_type(kind) else {
            continue;
        };
        let mask = match coding {
            Coding::Rgb(m) => Some(m),
            Coding::Indexed(bits, m) if bits > 1 => Some(m),
            _ => None,
        };
        out.push(Entry {
            look,
            width,
            height,
            retina,
            coding,
            data: data.to_vec(),
            mask: mask.and_then(|m| raw.iter().find(|(k, _)| *k == m).map(|(_, d)| d.to_vec())),
        });
    }
}

/// The file's pictures: the plain icon's before its other looks', the
/// largest and the richest first.
pub(super) fn entries(data: &[u8]) -> Result<Vec<Entry>, String> {
    if !is_icns(data) || data.len() < 8 {
        return Err("not an icon file".into());
    }
    let mut out = Vec::new();
    collect(&data[8..], None, &mut out);
    if out.is_empty() {
        return Err("no pictures in it".into());
    }
    let depth = |c: Coding| match c {
        Coding::Modern => 64,
        Coding::Rgb(_) => 32,
        Coding::Indexed(bits, _) => bits,
    };
    out.sort_by_key(|e| {
        (
            e.look.is_some(),
            e.look,
            std::cmp::Reverse((e.width * e.height, depth(e.coding))),
        )
    });
    Ok(out)
}

/// The first picture that decodes, for places that show one (popups).
pub(crate) fn largest(data: &[u8]) -> Option<Pixels> {
    entries(data).ok()?.iter().find_map(|e| e.decode().ok())
}

impl Entry {
    /// `512×512@2x`, `Dark · 32×32`, `16×16 · 8-bit`.
    fn name(&self) -> String {
        let scale = if self.retina { 2 } else { 1 };
        let mut s = String::new();
        if let Some(l) = self.look {
            s.push_str(l);
            s.push_str(" \u{b7} ");
        }
        s.push_str(&format!(
            "{}\u{d7}{}",
            self.width / scale,
            self.height / scale
        ));
        if self.retina {
            s.push_str("@2x");
        }
        match self.coding {
            Coding::Modern => {}
            Coding::Rgb(_) => s.push_str(" \u{b7} 24-bit"),
            Coding::Indexed(bits, _) => s.push_str(&format!(" \u{b7} {bits}-bit")),
        }
        s
    }

    fn format(&self) -> &'static str {
        match self.coding {
            Coding::Modern if self.data.starts_with(PNG) => "PNG",
            Coding::Modern if is_jp2(&self.data) => "JPEG 2000",
            Coding::Modern if self.data.starts_with(b"ARGB") => "ARGB",
            Coding::Modern => "unknown format",
            Coding::Rgb(_) => "RGB",
            Coding::Indexed(1, _) => "black and white",
            Coding::Indexed(..) => "indexed color",
        }
    }

    pub(super) fn decode(&self) -> Result<Pixels, String> {
        let (w, h) = (self.width, self.height);
        let n = (w * h) as usize;
        match self.coding {
            Coding::Modern if self.data.starts_with(PNG) => {
                let img = image::load_from_memory_with_format(&self.data, image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?
                    .into_rgba8();
                let (w, h) = img.dimensions();
                Ok((img.into_raw(), w, h))
            }
            Coding::Modern if is_jp2(&self.data) => jp2(&self.data),
            Coding::Modern => {
                let body = self
                    .data
                    .strip_prefix(b"ARGB")
                    .ok_or("its picture is in an unknown format")?;
                let (p, _) = unpack(body, n, 4).ok_or("its pixels are cut short")?;
                let mut out = Vec::with_capacity(n * 4);
                for i in 0..n {
                    // The system reads the colors as multiplied by the
                    // alpha already, and never over it.
                    let a = p[i];
                    let straight = |c: u8| match a {
                        0 => 0,
                        _ => ((c.min(a) as u32 * 255 + a as u32 / 2) / a as u32) as u8,
                    };
                    out.extend([p[n + i], p[2 * n + i], p[3 * n + i]].map(straight));
                    out.push(a);
                }
                Ok((out, w, h))
            }
            Coding::Rgb(_) => {
                // The 128 px one starts with four zero bytes.
                let body = if w == 128 {
                    self.data.strip_prefix(&[0; 4]).unwrap_or(&self.data)
                } else {
                    &self.data[..]
                };
                let mut out = Vec::with_capacity(n * 4);
                // Not packed, it's xRGB, a pixel at a time: by its length,
                // unless reading it as packed uses exactly all of it.
                let packed = unpack(body, n, 3);
                let raw = self.data.len() == n * 4
                    && packed.as_ref().is_none_or(|(_, used)| *used != body.len());
                if raw {
                    for px in self.data.as_chunks::<4>().0 {
                        out.extend([px[1], px[2], px[3], 255]);
                    }
                } else if let Some((p, _)) = packed {
                    for i in 0..n {
                        out.extend([p[i], p[n + i], p[2 * n + i], 255]);
                    }
                } else {
                    return Err("its pixels are cut short".into());
                }
                if let Some(mask) = self.mask.as_ref().filter(|m| m.len() >= n) {
                    for (px, a) in out.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
                        px[3] = *a;
                    }
                }
                Ok((out, w, h))
            }
            Coding::Indexed(bits, _) => {
                let plane = n.div_ceil(8);
                if self.data.len() < n * bits as usize / 8 {
                    return Err("its pixels are cut short".into());
                }
                // A 1-bit entry's mask is its second half.
                let mask = if bits == 1 {
                    self.data.get(plane..plane * 2)
                } else {
                    self.mask.as_ref().and_then(|m| m.get(plane..plane * 2))
                };
                let bit = |d: &[u8], i: usize| d[i / 8] >> (7 - i % 8) & 1 == 1;
                let mut out = Vec::with_capacity(n * 4);
                for i in 0..n {
                    let [r, g, b] = match bits {
                        1 if bit(&self.data, i) => [0; 3],
                        1 => [255; 3],
                        4 => PALETTE_4[(self.data[i / 2] >> (4 * (1 - i % 2)) & 15) as usize],
                        _ => palette_8(self.data[i]),
                    };
                    let a = if mask.is_none_or(|m| bit(m, i)) {
                        255
                    } else {
                        0
                    };
                    out.extend([r, g, b, a]);
                }
                Ok((out, w, h))
            }
        }
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// JPEG 2000: in its file format, or bare.
fn is_jp2(data: &[u8]) -> bool {
    data.starts_with(b"\0\0\0\x0cjP  ") || data.starts_with(&[0xff, 0x4f, 0xff, 0x51])
}

fn jp2(data: &[u8]) -> Result<Pixels, String> {
    use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};
    let img = Image::new(data, &DecodeSettings::default()).map_err(|e| e.to_string())?;
    let (w, h, alpha) = (img.width(), img.height(), img.has_alpha());
    let colors = img.color_space().num_channels() as usize;
    let mut ctx = DecoderContext::default();
    let px = img
        .decode(&mut ctx)
        .map_err(|e| e.to_string())?
        .data_u8()
        .map_err(|_| "decoding stopped".to_string())?;
    let each = colors + usize::from(alpha);
    if !matches!(colors, 1 | 3) || px.len() < (w * h) as usize * each {
        return Err(format!("JPEG 2000 with {colors} color channels"));
    }
    let mut out = Vec::with_capacity((w * h) as usize * 4);
    for p in px.chunks_exact(each) {
        let a = if alpha { p[colors] } else { 255 };
        out.extend([p[0], p[colors / 2], p[colors - 1], a]);
    }
    Ok((out, w, h))
}

/// Apple's run-length packing: `channels` planes of `n` bytes one after
/// another. A byte under 128 is that many and one more bytes as they are;
/// another repeats the next byte that many less 125 times. The planes and
/// how much of `data` they took; `None` when it ends before they do.
fn unpack(data: &[u8], n: usize, channels: usize) -> Option<(Vec<u8>, usize)> {
    let want = n * channels;
    let mut out = Vec::with_capacity(want);
    let mut i = 0;
    while out.len() < want {
        let c = *data.get(i)? as usize;
        if c < 128 {
            out.extend_from_slice(data.get(i + 1..i + c + 2)?);
            i += c + 2;
        } else {
            out.resize(out.len() + c - 125, *data.get(i + 1)?);
            i += 2;
        }
    }
    out.truncate(want);
    Some((out, i))
}

/// The Macintosh's 16 colors.
const PALETTE_4: [[u8; 3]; 16] = [
    [0xff, 0xff, 0xff],
    [0xfc, 0xf3, 0x05],
    [0xff, 0x64, 0x02],
    [0xdd, 0x08, 0x06],
    [0xf2, 0x08, 0x84],
    [0x46, 0x00, 0xa5],
    [0x00, 0x00, 0xd4],
    [0x02, 0xab, 0xea],
    [0x1f, 0xb7, 0x14],
    [0x00, 0x64, 0x11],
    [0x56, 0x2c, 0x05],
    [0x90, 0x71, 0x3a],
    [0xc0, 0xc0, 0xc0],
    [0x80, 0x80, 0x80],
    [0x40, 0x40, 0x40],
    [0x00, 0x00, 0x00],
];

/// The Macintosh's 256 colors: a 6×6×6 cube from white down (its black
/// last of all instead), then ten steps each of red, green, blue and gray.
fn palette_8(i: u8) -> [u8; 3] {
    const RAMP: [u8; 10] = [0xee, 0xdd, 0xbb, 0xaa, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    match i {
        0..=214 => [i / 36, i / 6 % 6, i % 6].map(|step| 255 - step * 51),
        255 => [0; 3],
        _ => {
            let k = (i - 215) as usize;
            let v = RAMP[k % 10];
            match k / 10 {
                0 => [v, 0, 0],
                1 => [0, v, 0],
                2 => [0, 0, v],
                _ => [v; 3],
            }
        }
    }
}

/// What the toolbar says of a picture, or why it can't be shown.
fn info(e: &Entry, count: usize, len: u64, error: Option<&str>) -> String {
    let mut s = format!(
        "ICNS \u{b7} {}\u{d7}{} px \u{b7} {} \u{b7} {} \u{b7} {}",
        e.width,
        e.height,
        e.format(),
        crate::language::counted(count, "picture", "pictures"),
        bytes_text(len)
    );
    if let Some(why) = error {
        s = format!("Can't read this picture: {why} \u{b7} {s}");
    }
    s
}

/// The viewer's tab: the picture, its zoom buttons and, with more than one
/// picture, the menu of them.
pub(super) fn open(
    tree: &mut WidgetTree,
    data: &[u8],
    len: u64,
    name: &str,
) -> Result<WidgetId, String> {
    let entries = entries(data)?;
    // The first that reads; none reading, the first one's error.
    let mut first_error = None;
    let (at, (rgba, width, height)) = entries
        .iter()
        .enumerate()
        .find_map(|(i, e)| match e.decode() {
            Ok(p) => Some((i, p)),
            Err(why) => {
                first_error.get_or_insert(why);
                None
            }
        })
        .ok_or_else(|| first_error.unwrap_or_default())?;
    let label = format!("Image {name}");
    let picture = |(rgba, width, height): Pixels, label: &str| {
        Picture::new(
            Source::Pixels {
                rgba,
                width,
                height,
            },
            (width as f32, height as f32),
            true,
            label.to_string(),
        )
    };
    let host = column_host(tree);
    let (bar, info_line) = header(tree, host, &info(&entries[at], entries.len(), len, None));
    let view = tree.add_child(host, picture((rgba, width, height), &label));
    if entries.len() > 1 {
        let names = entries.iter().map(Entry::name).collect();
        let shown = Rc::new(Cell::new(at));
        tree.add_child(
            bar,
            PopUpButton::new(names, at).small().on_change(move |cx, i| {
                let Some(e) = entries.get(i).filter(|_| shown.replace(i) != i) else {
                    return;
                };
                let made = e.decode();
                let text = info(
                    e,
                    entries.len(),
                    len,
                    made.as_ref().err().map(String::as_str),
                );
                if let Some(l) = cx.widget_mut::<Label>(info_line) {
                    l.set_text(text);
                }
                cx.set_hidden(view, made.is_err());
                if let Ok(p) = made
                    && let Some(w) = cx.widget_mut::<Picture>(view)
                {
                    *w = picture(p, &label);
                }
                cx.set_needs_layout();
            }),
        );
    }
    zoom_buttons(tree, bar, view);
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = kind.to_vec();
        v.extend((data.len() as u32 + 8).to_be_bytes());
        v.extend(data);
        v
    }

    fn file(parts: &[Vec<u8>]) -> Vec<u8> {
        entry(b"icns", &parts.concat())
    }

    fn png(size: u32, color: [u8; 4]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(size, size, image::Rgba(color))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    /// `n` bytes of `v`, packed.
    fn run(v: u8, mut n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        while n > 0 {
            let k = n.min(130);
            if k < 3 {
                out.push(k as u8 - 1);
                out.extend(std::iter::repeat_n(v, k));
            } else {
                out.extend([(k + 125) as u8, v]);
            }
            n -= k;
        }
        out
    }

    #[test]
    fn pictures_are_listed_largest_first_with_their_looks_after() {
        let dark = [
            entry(b"ic11", &png(32, [0, 0, 0, 255])),
            entry(b"ic07", &png(128, [0, 0, 0, 255])),
        ]
        .concat();
        let f = file(&[
            entry(b"TOC ", &[0; 16]),
            entry(b"icp4", &png(16, [1, 2, 3, 255])),
            entry(&[0xfd, 0xd9, 0x2f, 0xa8], &dark),
            entry(b"ic10", &png(1024, [1, 2, 3, 255])),
            entry(b"icnV", &[0; 4]),
        ]);
        let all = entries(&f).unwrap();
        let names: Vec<String> = all.iter().map(Entry::name).collect();
        assert_eq!(
            names,
            [
                "512\u{d7}512@2x",
                "16\u{d7}16",
                "Dark \u{b7} 128\u{d7}128",
                "Dark \u{b7} 16\u{d7}16@2x"
            ]
        );
        let (px, w, h) = all[0].decode().unwrap();
        assert_eq!((w, h, &px[..4]), (1024, 1024, &[1, 2, 3, 255][..]));
        // The same with a header of its own inside.
        let f = file(&[entry(b"slct", &file(&[entry(b"icp4", &png(16, [9; 4]))]))]);
        assert_eq!(entries(&f).unwrap()[0].name(), "Selected \u{b7} 16\u{d7}16");
    }

    #[test]
    fn packed_rgb_takes_its_mask_and_argb_its_own_alpha() {
        let rgb = [run(10, 256), run(20, 256), run(30, 256)].concat();
        let mut mask = vec![255; 256];
        mask[1] = 7;
        let f = file(&[entry(b"is32", &rgb), entry(b"s8mk", &mask)]);
        let (px, ..) = entries(&f).unwrap()[0].decode().unwrap();
        assert_eq!(&px[..8], &[10, 20, 30, 255, 10, 20, 30, 7]);

        // The 128 px one's four zero bytes; no mask: opaque.
        let n = 128 * 128;
        let rgb = [vec![0; 4], run(1, n), run(2, n), run(3, n)].concat();
        let (px, w, _) = entries(&file(&[entry(b"it32", &rgb)])).unwrap()[0]
            .decode()
            .unwrap();
        assert_eq!((w, &px[px.len() - 4..]), (128, &[1, 2, 3, 255][..]));

        let argb = [
            b"ARGB".to_vec(),
            run(128, 256),
            run(64, 256),
            run(0, 256),
            run(200, 256),
        ]
        .concat();
        let (px, ..) = entries(&file(&[entry(b"ic04", &argb)])).unwrap()[0]
            .decode()
            .unwrap();
        assert_eq!(&px[..4], &[128, 0, 255, 128], "multiplied by the alpha");

        // Not packed at all.
        let raw: Vec<u8> = [0, 200, 201, 202].repeat(256);
        let (px, ..) = entries(&file(&[entry(b"is32", &raw)])).unwrap()[0]
            .decode()
            .unwrap();
        assert_eq!(&px[..4], &[200, 201, 202, 255]);
    }

    #[test]
    fn classic_icons_use_the_system_palettes_and_a_bit_mask() {
        // 16×16: a 1-bit picture (first pixel black), its mask showing
        // the first two pixels only.
        let mut bw = vec![0u8; 64];
        bw[0] = 0x80;
        bw[32] = 0xc0;
        let mut four = vec![0u8; 128];
        four[0] = 0x3f;
        let mut eight = vec![0u8; 256];
        eight[..2].copy_from_slice(&[35, 215]);
        let f = file(&[
            entry(b"ics#", &bw),
            entry(b"ics4", &four),
            entry(b"ics8", &eight),
        ]);
        let all = entries(&f).unwrap();
        let start = |i: usize| all[i].decode().unwrap().0[..12].to_vec();
        assert_eq!(all[0].name(), "16\u{d7}16 \u{b7} 8-bit");
        assert_eq!(
            start(0),
            [255, 0, 0, 255, 0xee, 0, 0, 255, 255, 255, 255, 0]
        );
        assert_eq!(start(1), [0xdd, 8, 6, 255, 0, 0, 0, 255, 255, 255, 255, 0]);
        assert_eq!(
            start(2),
            [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 0]
        );
        assert_eq!(palette_8(255), [0; 3]);
        assert_eq!(palette_8(254), [0x11; 3]);
        assert_eq!(palette_8(214), [0, 0, 51]);
    }

    /// Broken files never panic: cut anywhere, or lying about lengths.
    #[test]
    fn broken_files_are_errors() {
        assert!(entries(b"").is_err());
        assert!(entries(b"icns").is_err());
        assert!(entries(&file(&[])).is_err());
        assert!(entries(&[b"icns\0\0\0\x10ic07".as_slice(), &[255; 4]].concat()).is_err());
        assert!(entries(b"icns\0\0\0\x10ic07\0\0\0\0").is_err(), "no length");
        let whole = file(&[
            entry(b"is32", &[run(1, 256), run(2, 256), run(3, 256)].concat()),
            entry(b"icp5", &png(32, [1; 4])),
            entry(b"icl8", &[0; 1024]),
        ]);
        for cut in 0..whole.len() {
            for e in entries(&whole[..cut]).unwrap_or_default() {
                let _ = e.decode();
            }
        }
        let e = &entries(&file(&[entry(b"is32", &[200])])).unwrap()[0];
        assert!(e.decode().is_err());
    }

    /// The fixture's files (`fixtures/viewers`): what `iconutil` writes,
    /// and one with every way a picture is stored, all drawing the same
    /// ring: opaque in it, nothing at its middle.
    #[test]
    fn the_fixtures_pictures_all_read() {
        let files: [(&str, &[u8], usize); 2] = [
            (
                "icon.icns",
                include_bytes!("../../../../fixtures/viewers/images/icon.icns"),
                8,
            ),
            (
                "icon-every-kind.icns",
                include_bytes!("../../../../fixtures/viewers/images/icon-every-kind.icns"),
                10,
            ),
        ];
        for (name, data, count) in files {
            let all = entries(data).unwrap();
            assert_eq!(all.len(), count, "{name}");
            for e in &all {
                let (px, w, h) = e
                    .decode()
                    .unwrap_or_else(|why| panic!("{}: {why}", e.name()));
                assert_eq!((w, h), (e.width, e.height));
                let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
                assert_eq!(alpha(w / 2, h / 2), 0, "{} in {name}", e.name());
                assert!(alpha(w / 8, h / 2) > 200, "{} in {name}", e.name());
            }
        }
    }

    /// The tab opens on the largest picture that reads.
    #[test]
    fn the_tab_skips_a_broken_picture() {
        let f = file(&[
            entry(b"ic09", b"junk"),
            entry(b"icp4", &png(16, [1, 2, 3, 255])),
        ]);
        let mut tree = WidgetTree::new();
        let host = open(&mut tree, &f, f.len() as u64, "a.icns").unwrap();
        let bar = tree.children(host)[0];
        let line = tree.children(bar)[0];
        let text = tree
            .get_mut_quiet::<Label>(line)
            .unwrap()
            .text()
            .to_string();
        assert!(
            text.starts_with("ICNS \u{b7} 16\u{d7}16 px \u{b7} PNG \u{b7} 2 pictures"),
            "{text}"
        );
        assert_eq!(tree.children(bar).len(), 3, "the line, the menu, the zoom");
    }
}
