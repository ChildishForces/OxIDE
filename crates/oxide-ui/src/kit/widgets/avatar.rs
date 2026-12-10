//! An avatar: a person's picture in a circle, as GitHub shows authors
//! beside their comments. Until the picture arrives (its owner fetches it
//! and hands it over with [`Avatar::set_image`]), the login's first
//! letter on a colour picked from the login, the welcome screen's project
//! tiles' colours, so the same person keeps the same colour.

use oxide_render::{Color, Frame, Quad, ShapedLine, Surface};
use taffy::{Dimension, Size, Style};

use crate::kit::widgets::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme;

pub struct Avatar {
    login: String,
    size: f32,
    /// The picture, once it's here.
    surface: Option<Surface>,
    /// The initial, shaped at a scale in a colour.
    shaped: Option<(f32, Color, ShapedLine)>,
}

impl Avatar {
    /// `login`'s avatar, `size` logical px across.
    pub fn new(login: impl Into<String>, size: f32) -> Self {
        Self {
            login: login.into(),
            size,
            surface: None,
            shaped: None,
        }
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    pub fn has_image(&self) -> bool {
        self.surface.is_some()
    }

    /// The picture arrived (straight-alpha RGBA, any size: it's scaled to
    /// the circle). Change it through `tree.get_mut`, which repaints it.
    pub fn set_image(&mut self, frame: Frame) {
        let surface = Surface::new();
        surface.set_frame(frame);
        self.surface = Some(surface);
    }

    /// The colour behind the initial: one of the project tiles', by the
    /// login's hash.
    pub fn colour_index(login: &str) -> usize {
        let h = login
            .to_lowercase()
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
        h as usize % theme::PROJECT_ICONS.len()
    }

    fn initial(&self) -> String {
        self.login
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_else(|| "?".into())
    }
}

impl Widget for Avatar {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(self.size),
                height: Dimension::length(self.size),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (self.size, self.size)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let r = b.w.min(b.h) / 2.0;
        if let Some(s) = &self.surface {
            cx.scene.surface(s.id(), b, 1.0, r);
            // A hairline round it, as GitHub's, so a white picture keeps
            // its shape on a light background.
            cx.scene.quad(
                Quad::fill(b, Color::rgba(0.0, 0.0, 0.0, 0.0))
                    .rounded(r)
                    .border(1.0, theme::BORDER.get()),
            );
            return;
        }
        let fill = theme::PROJECT_ICONS[Self::colour_index(&self.login)].get();
        cx.scene.quad(Quad::fill(b, fill).rounded(r));
        let s = cx.scale;
        let colour = theme::PROJECT_ICON_TEXT.get();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(sc, c, _)| *sc != s || *c != colour)
        {
            let mut style = ui_style((self.size * 0.45).max(8.0));
            style.weight = 600.0;
            let line = cx.text.shape_line(&self.initial(), &[], colour, &style, s);
            self.shaped = Some((s, colour, line));
        }
        let Some((_, _, line)) = &self.shaped else {
            return;
        };
        let (w, h) = (line.width / s, line.height / s);
        let x = ((b.x + (b.w - w) / 2.0) * s).round() / s;
        let y = ((b.y + (b.h - h) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, line, (x, y));
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.login.clone())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(self.login.as_str());
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_login_keeps_its_colour_and_initial() {
        assert_eq!(
            Avatar::colour_index("Octocat"),
            Avatar::colour_index("octocat")
        );
        assert_eq!(Avatar::new("octocat", 40.0).initial(), "O");
        assert_eq!(Avatar::new("-bot", 40.0).initial(), "B");
        assert_eq!(Avatar::new("", 40.0).initial(), "?");
    }
}
