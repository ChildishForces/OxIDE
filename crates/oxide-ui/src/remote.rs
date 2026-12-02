//! A window over a wire (ADR 0023's frame-streaming spike, A2): a
//! headless OxIDE (`OXIDE_SERVE=addr`) sends its frames, and a thin window
//! (`spikes/remote-spike`) sends its input back. Each message is a `u32`
//! length, then the body.
//!
//! Input carries a sequence number; each frame says the last one it
//! includes, so the client can time input to screen.

use std::io::{Read, Write};

use oxide_render::remote::{Reader, write_bytes, write_f32, write_rect, write_u32, write_u64};

/// What the window sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// The window's size (logical px) and scale.
    Resize {
        w: f32,
        h: f32,
        scale: f32,
    },
    Move {
        x: f32,
        y: f32,
    },
    /// `button`: 0 left, 1 right, 2 middle.
    Button {
        pressed: bool,
        button: u32,
        x: f32,
        y: f32,
    },
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        precise: bool,
    },
    /// A key pressed: its keystroke (`cmd+shift+f`, as the keymap writes
    /// them) and the text it types, if any.
    Key {
        keystroke: String,
        text: String,
    },
    /// Text from an input method.
    Text(String),
    /// A menu item (its action), and whether by its key equivalent.
    Menu {
        action: String,
        by_key: bool,
    },
    /// The modifier keys held: shift 1, ctrl 2, alt 4, super 8.
    Modifiers(u32),
    /// The window's picture was lost (a resize): send the whole frame.
    Full,
}

impl Input {
    pub fn encode(&self, seq: u64, out: &mut Vec<u8>) {
        let mut b = Vec::new();
        write_u64(&mut b, seq);
        match self {
            Self::Resize { w, h, scale } => {
                write_u32(&mut b, 0);
                write_f32(&mut b, *w);
                write_f32(&mut b, *h);
                write_f32(&mut b, *scale);
            }
            Self::Move { x, y } => {
                write_u32(&mut b, 1);
                write_f32(&mut b, *x);
                write_f32(&mut b, *y);
            }
            Self::Button {
                pressed,
                button,
                x,
                y,
            } => {
                write_u32(&mut b, 2);
                write_u32(&mut b, u32::from(*pressed));
                write_u32(&mut b, *button);
                write_f32(&mut b, *x);
                write_f32(&mut b, *y);
            }
            Self::Scroll {
                x,
                y,
                dx,
                dy,
                precise,
            } => {
                write_u32(&mut b, 3);
                for v in [x, y, dx, dy] {
                    write_f32(&mut b, *v);
                }
                write_u32(&mut b, u32::from(*precise));
            }
            Self::Key { keystroke, text } => {
                write_u32(&mut b, 4);
                write_bytes(&mut b, keystroke.as_bytes());
                write_bytes(&mut b, text.as_bytes());
            }
            Self::Text(t) => {
                write_u32(&mut b, 5);
                write_bytes(&mut b, t.as_bytes());
            }
            Self::Menu { action, by_key } => {
                write_u32(&mut b, 6);
                write_bytes(&mut b, action.as_bytes());
                write_u32(&mut b, u32::from(*by_key));
            }
            Self::Modifiers(m) => {
                write_u32(&mut b, 7);
                write_u32(&mut b, *m);
            }
            Self::Full => write_u32(&mut b, 8),
        }
        write_u32(out, b.len() as u32);
        out.extend_from_slice(&b);
    }

    pub fn decode(body: &[u8]) -> Result<(u64, Self), String> {
        let mut r = Reader::new(body);
        let seq = r.u64()?;
        let s = |r: &mut Reader| -> Result<String, String> {
            Ok(String::from_utf8_lossy(r.bytes()?).into_owned())
        };
        let input = match r.u32()? {
            0 => Self::Resize {
                w: r.f32()?,
                h: r.f32()?,
                scale: r.f32()?,
            },
            1 => Self::Move {
                x: r.f32()?,
                y: r.f32()?,
            },
            2 => Self::Button {
                pressed: r.u32()? != 0,
                button: r.u32()?,
                x: r.f32()?,
                y: r.f32()?,
            },
            3 => Self::Scroll {
                x: r.f32()?,
                y: r.f32()?,
                dx: r.f32()?,
                dy: r.f32()?,
                precise: r.u32()? != 0,
            },
            4 => Self::Key {
                keystroke: s(&mut r)?,
                text: s(&mut r)?,
            },
            5 => Self::Text(s(&mut r)?),
            6 => Self::Menu {
                action: s(&mut r)?,
                by_key: r.u32()? != 0,
            },
            7 => Self::Modifiers(r.u32()?),
            8 => Self::Full,
            t => return Err(format!("unknown input {t}")),
        };
        Ok((seq, input))
    }
}

/// A frame's header: what the server says besides the scene.
#[derive(Clone, Debug, Default)]
pub struct FrameHead {
    /// The last input this frame includes.
    pub seq: u64,
    /// The whole window (the client's damage is everything).
    pub full: bool,
    /// Logical px, and scale.
    pub size: (f32, f32),
    pub scale: f32,
    /// What changed (logical px); with `full`, ignored.
    pub damage: Vec<oxide_render::Rect>,
    /// Pixel moves applied before the damage: rect, dx, dy.
    pub blits: Vec<(oxide_render::Rect, f32, f32)>,
    /// The server's time painting it, ms.
    pub paint_ms: f32,
}

impl FrameHead {
    pub fn encode(&self, out: &mut Vec<u8>) {
        write_u64(out, self.seq);
        write_u32(out, u32::from(self.full));
        write_f32(out, self.size.0);
        write_f32(out, self.size.1);
        write_f32(out, self.scale);
        write_u32(out, self.damage.len() as u32);
        for r in &self.damage {
            write_rect(out, *r);
        }
        write_u32(out, self.blits.len() as u32);
        for (r, dx, dy) in &self.blits {
            write_rect(out, *r);
            write_f32(out, *dx);
            write_f32(out, *dy);
        }
        write_f32(out, self.paint_ms);
    }

    pub fn decode(r: &mut Reader) -> Result<Self, String> {
        let seq = r.u64()?;
        let full = r.u32()? != 0;
        let size = (r.f32()?, r.f32()?);
        let scale = r.f32()?;
        let n = r.u32()? as usize;
        let mut damage = Vec::with_capacity(n);
        for _ in 0..n {
            damage.push(r.rect()?);
        }
        let n = r.u32()? as usize;
        let mut blits = Vec::with_capacity(n);
        for _ in 0..n {
            blits.push((r.rect()?, r.f32()?, r.f32()?));
        }
        Ok(Self {
            seq,
            full,
            size,
            scale,
            damage,
            blits,
            paint_ms: r.f32()?,
        })
    }
}

/// One length-prefixed message from `from` (`None` at the end).
pub fn read_message(from: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match from.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut body = vec![0u8; u32::from_le_bytes(len) as usize];
    from.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Write one length-prefixed message.
pub fn write_message(to: &mut impl Write, body: &[u8]) -> std::io::Result<()> {
    to.write_all(&(body.len() as u32).to_le_bytes())?;
    to.write_all(body)?;
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_and_heads_round_trip() {
        let inputs = [
            Input::Resize {
                w: 800.0,
                h: 600.0,
                scale: 2.0,
            },
            Input::Button {
                pressed: true,
                button: 1,
                x: 3.0,
                y: 4.0,
            },
            Input::Key {
                keystroke: "cmd+shift+f".into(),
                text: String::new(),
            },
            Input::Text("é".into()),
            Input::Menu {
                action: "git.commit".into(),
                by_key: true,
            },
            Input::Full,
        ];
        for (i, input) in inputs.iter().enumerate() {
            let mut buf = Vec::new();
            input.encode(i as u64, &mut buf);
            let body = read_message(&mut &buf[..]).unwrap().unwrap();
            assert_eq!(Input::decode(&body).unwrap(), (i as u64, input.clone()));
        }
        let head = FrameHead {
            seq: 9,
            full: false,
            size: (10.0, 20.0),
            scale: 2.0,
            damage: vec![oxide_render::Rect::new(1.0, 2.0, 3.0, 4.0)],
            blits: vec![(oxide_render::Rect::new(0.0, 0.0, 5.0, 5.0), 0.0, -2.0)],
            paint_ms: 1.5,
        };
        let mut buf = Vec::new();
        head.encode(&mut buf);
        let back = FrameHead::decode(&mut Reader::new(&buf)).unwrap();
        assert_eq!(
            (back.seq, back.damage, back.blits),
            (9, head.damage, head.blits)
        );
    }
}
