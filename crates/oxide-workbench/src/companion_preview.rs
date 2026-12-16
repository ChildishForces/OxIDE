//! The Preview window on phones (ADR 0026): what it shows, a picture of it
//! while some phone is looking, and the changes a phone may make: another
//! of the file's previews, the device, light or dark, Refresh.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use oxide_companion::proto::act::{PreviewChange, Scope};
use oxide_companion::proto::msg::{
    MAX_PICTURE, MAX_PREVIEW_ERROR, MAX_PREVIEW_NAMES, MAX_TITLE, Preview, PreviewDevice,
    PreviewPicture, PreviewState, Refusal, Scopes,
};
use oxide_ui::kit::WidgetTree;

use crate::Workbench;
use crate::agents::cut_for_phones as cut;
use crate::companion::{name_for_phones, previews_watched, publish_preview, running};
use crate::preview_panel::{PaneState, PreviewStatus};

type Picture = (PreviewPicture, Arc<[u8]>);

/// A picture's longer side at most, in pixels: a phone's screen.
const MAX_SIDE: u32 = 1800;
/// A PNG past this is sent as a JPEG (a photo, say), if nothing in it is
/// clear: a JPEG would draw that black.
const BIG_PNG: usize = 2 << 20;

#[derive(Default)]
pub(crate) struct PhonePreview {
    sent: Option<Preview>,
    /// What the last picture was asked for; `None` while no phone looks.
    pictured: Option<PreviewStatus>,
    picture: Option<Picture>,
    /// The file the picture is of.
    of: Option<std::path::PathBuf>,
    /// The next picture, being packed on a worker.
    making: Option<Receiver<Option<Picture>>>,
}

impl Workbench {
    /// Tells phones what the Preview window shows, if it changed; while one
    /// is looking, has a picture taken of each new state.
    pub(crate) fn tell_phones_preview(&mut self) {
        let Some(key) = self.companion.key().filter(|_| running()) else {
            return;
        };
        if self.sync_phone_preview(previews_watched()) {
            let p = &self.companion.preview;
            let bytes = p.picture.as_ref().map(|(_, b)| b.clone());
            publish_preview(key, p.sent.clone().map(|n| (n, bytes)));
        }
    }

    /// Brings what phones are to see of the Preview window up to date;
    /// whether it changed. `watched`: some phone is showing a preview.
    fn sync_phone_preview(&mut self, watched: bool) -> bool {
        let status = self
            .preview_panel
            .status()
            .filter(|s| !s.previews.is_empty());
        if status.is_none() && self.companion.preview.sent.is_none() {
            return false;
        }
        let taken = self.preview_panel.take_picture();
        let p = &mut self.companion.preview;
        if let Some((width, height, pixels)) = taken {
            let (tx, rx) = channel();
            p.making = Some(rx);
            let wake = self.waker.clone();
            let _ = std::thread::Builder::new()
                .name("preview-picture".into())
                .spawn(move || {
                    let _ = tx.send(pack(width, height, &pixels));
                    if let Some(w) = wake {
                        w.wake();
                    }
                });
        }
        if let Some(made) = p.making.as_ref().and_then(|rx| rx.try_recv().ok()) {
            p.making = None;
            if made.is_some() {
                p.picture = made;
            }
        }
        let file = status.as_ref().map(|s| s.file.clone());
        if p.of != file {
            p.of = file;
            p.picture = None;
            p.making = None;
        }
        if !watched {
            p.pictured = None;
        } else if let Some(s) = &status
            && s.state == PaneState::Ready
            && p.pictured.as_ref() != Some(s)
        {
            p.pictured = Some(s.clone());
            self.preview_panel.ask_picture();
            // Taken on the window's next pass, which may have no frame.
            if let Some(w) = &self.waker {
                w.wake();
            }
        }
        let now = status.map(|s| {
            let file = s.file.strip_prefix(&self.root_dir).unwrap_or(&s.file);
            Preview {
                project: crate::companion::project_id(&self.root_dir),
                project_name: name_for_phones(&self.root_dir.file_name().map_or_else(
                    || self.root_dir.display().to_string(),
                    |n| n.to_string_lossy().to_string(),
                )),
                file: cut(&file.display().to_string(), MAX_TITLE),
                selected: s.selected as u32,
                previews: s
                    .previews
                    .iter()
                    .take(MAX_PREVIEW_NAMES)
                    .map(|n| name_for_phones(n))
                    .collect(),
                devices: s
                    .devices
                    .iter()
                    .take(MAX_PREVIEW_NAMES)
                    .map(|(id, name)| PreviewDevice {
                        id: id.clone(),
                        name: name_for_phones(name),
                    })
                    .collect(),
                // None chosen: it's on the first.
                device: s
                    .device
                    .clone()
                    .or_else(|| s.devices.first().map(|(id, _)| id.clone())),
                dark: s.dark,
                state: match &s.state {
                    PaneState::Idle => PreviewState::Idle {},
                    PaneState::Working(step) => PreviewState::Working {
                        step: cut(step, MAX_TITLE),
                    },
                    PaneState::Ready => PreviewState::Ready {},
                    PaneState::Failed(why) => PreviewState::Failed {
                        message: cut(why, MAX_PREVIEW_ERROR),
                    },
                },
                picture: self.companion.preview.picture.as_ref().map(|(p, _)| *p),
            }
        });
        let p = &mut self.companion.preview;
        let changed = now != p.sent;
        p.sent = now;
        changed
    }

    /// A phone's change to the Preview window, while it shows the `file`
    /// the phone saw: as its own controls make it. It shows the window if
    /// it's hidden, as an agent's does, and runs the project's code, so it
    /// needs the Prompt permission and a trusted project.
    pub(crate) fn change_phone_preview(
        &mut self,
        tree: &mut WidgetTree,
        file: &str,
        change: &PreviewChange,
        scopes: &Scopes,
    ) -> Result<(), Refusal> {
        if !scopes.prompt {
            return Err(Refusal::Scope {
                needed: Scope::Prompt,
            });
        }
        if self.safe.on {
            return Err(Refusal::NotAllowed {});
        }
        let status = self.preview_panel.status();
        let (Some(s), Some(sent)) = (status, &self.companion.preview.sent) else {
            return Err(Refusal::UnknownRequest {});
        };
        if sent.file != file {
            return Err(Refusal::UnknownRequest {});
        }
        match change {
            PreviewChange::Select { preview } => {
                if *preview as usize >= s.previews.len() {
                    return Err(Refusal::UnknownRequest {});
                }
                self.preview_panel.select(*preview as usize);
            }
            PreviewChange::Device { device } => {
                let Some(i) = s.devices.iter().position(|(id, _)| id == device) else {
                    return Err(Refusal::UnknownRequest {});
                };
                self.preview_panel.choose_device(i);
            }
            PreviewChange::Appearance { dark } => self.preview_panel.set_dark(*dark),
            PreviewChange::Refresh {} => self.preview_panel.refresh(),
        }
        self.show_tool_window(tree, &Self::preview_action(), false);
        if let Some(w) = &self.waker {
            w.wake();
        }
        Ok(())
    }
}

/// A picture for a phone: what's drawn (the clear edges round it cut off),
/// no larger than a phone's screen, as a PNG or, when that's big and has no
/// clear pixels, a JPEG.
fn pack(width: u32, height: u32, pixels: &[u8]) -> Option<Picture> {
    use image::imageops::{self, FilterType};
    let mut img = image::RgbaImage::from_raw(width, height, pixels.to_vec())?;
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p.0[3] != 0 {
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    if (x0, y0, x1, y1) != (0, 0, width, height) {
        img = imageops::crop_imm(&img, x0, y0, x1 - x0, y1 - y0).to_image();
    }
    let longest = img.width().max(img.height());
    if longest > MAX_SIDE {
        let fit = |n: u32| ((n as u64 * MAX_SIDE as u64 / longest as u64) as u32).max(1);
        img = imageops::resize(
            &img,
            fit(img.width()),
            fit(img.height()),
            FilterType::Triangle,
        );
    }
    let (width, height) = img.dimensions();
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    if out.get_ref().len() > BIG_PNG && img.pixels().all(|p| p.0[3] == 255) {
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        out = std::io::Cursor::new(Vec::new());
        rgb.write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    }
    let bytes = out.into_inner();
    if bytes.len() as u64 > MAX_PICTURE {
        return None;
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Some((
        PreviewPicture {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            size: bytes.len() as u64,
        },
        bytes.into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use crate::live_preview::test_session::{Log, TestSession};
    use crate::live_preview::{LivePreviewContribution, PreviewMarker, Wake};

    /// The Preview window as a phone sees and changes it: told of the file
    /// it's on, pictured only while a phone looks and once a build, and
    /// changed only with the Prompt permission, in a trusted project, for
    /// the file the phone saw.
    #[test]
    fn a_phone_sees_and_changes_the_preview_window() {
        let dir = std::env::temp_dir().join(format!("oxide-phone-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        let path = dir.join("ui/a.pv");
        let text = "@one\n@two\n";
        std::fs::write(&path, text).unwrap();
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let log: Rc<RefCell<Log>> = Rc::default();
        let made = log.clone();
        let contribution = LivePreviewContribution {
            extensions: vec!["pv"],
            find: |_, text| {
                let lines = text.lines().enumerate().filter(|(_, l)| l.starts_with('@'));
                lines
                    .map(|(line, l)| PreviewMarker {
                        line,
                        name: l[1..].to_string(),
                    })
                    .collect()
            },
            devices: None,
            start: Rc::new(move |_| Box::new(TestSession::new(made.clone(), (80, 40)))),
        };
        assert!(!wb.sync_phone_preview(true), "nothing to say");
        let editor = tree.add_child(
            wb.preview_panel.root,
            oxide_editor::EditorView::new(text, Some(path.clone()), Box::new(|_| Vec::new())),
        );
        wb.preview_panel.send(&mut tree, &path, 0, contribution);
        let wake: Wake = Arc::new(|| {});
        let sync = |wb: &mut Workbench, tree: &mut WidgetTree| {
            wb.preview_panel.sync(tree, Some(editor), true, Some(&wake));
        };
        sync(&mut wb, &mut tree);
        // No phone looks: told what shows, with no picture taken.
        assert!(wb.sync_phone_preview(false));
        let sent = |wb: &Workbench| wb.companion.preview.sent.clone().unwrap();
        let p = sent(&wb);
        assert_eq!(p.file, Path::new("ui").join("a.pv").display().to_string());
        assert_eq!((p.previews.len(), p.selected, p.dark), (2, 0, true));
        assert_eq!((p.state, p.picture), (PreviewState::Ready {}, None));
        assert!(!wb.sync_phone_preview(false), "once");
        // One looks: a picture, and the same one until it's built again.
        let picture = |wb: &mut Workbench, tree: &mut WidgetTree, not: Option<u64>| {
            for _ in 0..500 {
                wb.sync_phone_preview(true);
                sync(wb, tree);
                if let Some(p) = sent(wb).picture.filter(|p| Some(p.id) != not) {
                    return Some(p);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            None
        };
        let first = picture(&mut wb, &mut tree, None).expect("a picture");
        assert_eq!((first.width, first.height), (80, 40));
        for _ in 0..5 {
            sync(&mut wb, &mut tree);
            assert!(!wb.sync_phone_preview(true), "one picture a build");
        }
        // What a phone may change.
        let file = p.file.as_str();
        let dark = PreviewChange::Appearance { dark: false };
        let no_prompt = Scopes {
            prompt: false,
            ..Scopes::DEFAULT
        };
        let all = Scopes::DEFAULT;
        assert!(matches!(
            wb.change_phone_preview(&mut tree, file, &dark, &no_prompt),
            Err(Refusal::Scope {
                needed: Scope::Prompt
            })
        ));
        for (file, change) in [
            ("ui/other.pv", dark.clone()),
            (file, PreviewChange::Select { preview: 2 }),
            (
                file,
                PreviewChange::Device {
                    device: "nope".into(),
                },
            ),
        ] {
            assert_eq!(
                wb.change_phone_preview(&mut tree, file, &change, &all),
                Err(Refusal::UnknownRequest {}),
                "{file} {change:?}"
            );
        }
        wb.safe.on = true;
        assert_eq!(
            wb.change_phone_preview(&mut tree, file, &PreviewChange::Refresh {}, &all),
            Err(Refusal::NotAllowed {})
        );
        wb.safe.on = false;
        sync(&mut wb, &mut tree);
        assert!(log.borrow().dark.is_empty() && log.borrow().texts.is_empty());
        for change in [
            dark,
            PreviewChange::Select { preview: 1 },
            PreviewChange::Refresh {},
        ] {
            assert_eq!(
                wb.change_phone_preview(&mut tree, file, &change, &all),
                Ok(())
            );
        }
        sync(&mut wb, &mut tree);
        assert_eq!(log.borrow().dark, [false]);
        assert_eq!(log.borrow().texts.len(), 1, "built again");
        assert!(wb.sync_phone_preview(true));
        let now = sent(&wb);
        assert_eq!((now.selected, now.dark), (1, false));
        assert!(
            picture(&mut wb, &mut tree, Some(first.id)).is_some(),
            "a new picture of it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_is_what_is_drawn_no_larger_than_a_phone() {
        // A 2,000 by 10 bar in a clear room.
        let (w, h) = (2200u32, 50u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 20..30 {
            for x in 100..2100 {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[200, 30, 30, 255]);
            }
        }
        let (p, bytes) = pack(w, h, &px).unwrap();
        assert_eq!((p.width, p.height), (1800, 9));
        assert_eq!(p.size, bytes.len() as u64);
        let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(900, 4).0, [200, 30, 30, 255]);
        let (q, _) = pack(w, h, &px).unwrap();
        assert_ne!(p.id, q.id, "another picture, another id");
        assert!(pack(w, h, &vec![0u8; px.len()]).is_none(), "all clear");
        assert!(pack(3, 3, &[0; 4]).is_none(), "not a whole frame");
    }
}
