//! What the window shows about installed apps besides the result of a check.
//! Everything is read in the background when it is needed for the first time.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui::{self, ColorImage, IconData, TextureHandle, TextureOptions};
use eframe::icon_data;
use objc2::AllocAnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use tiff::decoder::{Decoder, DecodingResult};
use yaumm_core::inventory;
use yaumm_core::signature;

const OWN_ICON: &[u8] = include_bytes!("icon.png");
/// The size in points, so a Retina display gets twice as many pixels.
const ICON_SIZE: f64 = 64.0;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub bundle_id: Option<String>,
    pub publisher: Option<String>,
}

enum Request {
    Icon(PathBuf),
    Facts(PathBuf),
}

enum Answer {
    Icon(PathBuf, ColorImage),
    Facts(PathBuf, Facts),
}

pub struct Apps {
    context: egui::Context,
    requests: Sender<Request>,
    answers: Receiver<Answer>,
    /// `None` as long as there is nothing to show.
    icons: HashMap<PathBuf, Option<TextureHandle>>,
    facts: HashMap<PathBuf, Option<Facts>>,
    own_icon: Option<TextureHandle>,
}

impl Apps {
    pub fn new(context: &egui::Context) -> Self {
        let (requests, request_receiver) = mpsc::channel();
        let (answer_sender, answers) = mpsc::channel();
        let background = context.clone();
        thread::spawn(move || {
            for request in request_receiver {
                let Some(answer) = answer(request) else {
                    continue;
                };
                if answer_sender.send(answer).is_err() {
                    return;
                }
                background.request_repaint();
            }
        });
        let own_icon = own_icon().map(|icon| {
            let size = [icon.width as usize, icon.height as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
            context.load_texture("YaUMM", image, smooth())
        });
        Self {
            context: context.clone(),
            requests,
            answers,
            icons: HashMap::new(),
            facts: HashMap::new(),
            own_icon,
        }
    }

    pub fn own_icon(&self) -> Option<&TextureHandle> {
        self.own_icon.as_ref()
    }

    pub fn icon(&mut self, app: &Path) -> Option<TextureHandle> {
        self.receive();
        if let Some(icon) = self.icons.get(app) {
            return icon.clone();
        }
        self.icons.insert(app.to_owned(), None);
        self.request(Request::Icon(app.to_owned()));
        None
    }

    pub fn facts(&mut self, app: &Path) -> Option<Facts> {
        self.receive();
        if let Some(facts) = self.facts.get(app) {
            return facts.clone();
        }
        self.facts.insert(app.to_owned(), None);
        self.request(Request::Facts(app.to_owned()));
        None
    }

    /// Reads everything again, because an update may have changed it. The old
    /// icons stay until the new ones are there.
    pub fn refresh(&mut self) {
        self.facts.clear();
        for app in self.icons.keys() {
            self.request(Request::Icon(app.clone()));
        }
    }

    fn request(&self, request: Request) {
        // Fails only if the thread is gone, i.e. while the window closes.
        let _ = self.requests.send(request);
    }

    fn receive(&mut self) {
        for answer in self.answers.try_iter() {
            match answer {
                Answer::Icon(app, image) => {
                    let name = app.display().to_string();
                    let texture = self.context.load_texture(name, image, smooth());
                    self.icons.insert(app, Some(texture));
                }
                Answer::Facts(app, facts) => {
                    self.facts.insert(app, Some(facts));
                }
            }
        }
    }
}

/// The icon is shown in several sizes, all smaller than the original.
fn smooth() -> TextureOptions {
    TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))
}

pub fn own_icon() -> Option<IconData> {
    icon_data::from_png_bytes(OWN_ICON).ok()
}

fn answer(request: Request) -> Option<Answer> {
    match request {
        Request::Icon(app) => {
            let icon = read_icon(&app)?;
            Some(Answer::Icon(app, icon))
        }
        Request::Facts(app) => {
            let facts = Facts {
                bundle_id: inventory::bundle_id(&app),
                publisher: signature::publisher_name(&app),
            };
            Some(Answer::Facts(app, facts))
        }
    }
}

/// Asks macOS, which also knows icons without a file of their own.
fn read_icon(app: &Path) -> Option<ColorImage> {
    if !app.exists() {
        return None;
    }
    let tiff = autoreleasepool(|_| {
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(app.to_str()?));
        let size = NSSize::new(ICON_SIZE, ICON_SIZE);
        // The original contains all sizes, which is more than 70 MB per app.
        let small = NSImage::initWithSize(NSImage::alloc(), size);
        #[expect(deprecated, reason = "the replacement needs unsafe code")]
        small.lockFocus();
        icon.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), size));
        #[expect(deprecated, reason = "the replacement needs unsafe code")]
        small.unlockFocus();
        Some(small.TIFFRepresentation()?.to_vec())
    })?;
    decode(&tiff)
}

/// The number of bits per colour depends on the display.
fn decode(tiff: &[u8]) -> Option<ColorImage> {
    let mut decoder = Decoder::new(Cursor::new(tiff)).ok()?;
    let (width, height) = decoder.dimensions().ok()?;
    let pixels = match decoder.read_image().ok()? {
        DecodingResult::U8(values) => values,
        DecodingResult::U16(values) => values
            .into_iter()
            .map(|value| value.to_be_bytes()[0])
            .collect(),
        DecodingResult::F16(values) => values
            .into_iter()
            .map(|value| to_byte(value.to_f32()))
            .collect(),
        DecodingResult::F32(values) => values.into_iter().map(to_byte).collect(),
        _ => return None,
    };
    let size = [usize::try_from(width).ok()?, usize::try_from(height).ok()?];
    (pixels.len() == size[0] * size[1] * 4)
        .then(|| ColorImage::from_rgba_premultiplied(size, &pixels))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is limited to the range of a byte"
)]
fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_read_in_the_background() {
        let icon = thread::spawn(|| read_icon(Path::new("/System/Applications/Calculator.app")))
            .join()
            .unwrap()
            .unwrap();
        assert!((64..=256).contains(&icon.resolution()[0]));
        // The icon is opaque in the middle and has round corners.
        let pixels = icon.pixels();
        assert_eq!(pixels[0].a(), 0);
        assert!(pixels.iter().filter(|pixel| pixel.a() == 255).count() > pixels.len() / 3);
    }

    #[test]
    fn missing_apps_have_no_icon() {
        assert!(read_icon(Path::new("/Applications/Does not exist.app")).is_none());
        assert!(decode(b"MM\0*").is_none());
    }

    #[test]
    fn own_icon_is_readable() {
        assert_eq!(own_icon().unwrap().width, 256);
    }

    #[test]
    fn facts_are_read_from_the_app() {
        let app = PathBuf::from("/System/Applications/Calculator.app");
        let Some(Answer::Facts(_, facts)) = answer(Request::Facts(app)) else {
            panic!("no answer");
        };
        assert_eq!(facts.bundle_id.as_deref(), Some("com.apple.calculator"));
        assert_eq!(facts.publisher.as_deref(), Some("Apple"));
    }
}
