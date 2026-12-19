//! Renders the pages requested by the in-window PDF reader.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SIDE: f32 = 1800.0;

enum Reply {
    Document(Result<Vec<Vec2>, &'static str>),
    Page(usize, Result<ColorImage, &'static str>),
}

pub struct Preview {
    pub path: PathBuf,
    pub name: String,
    pub sender: Option<(String, i64)>,
    pub index: usize,
    pub sizes: Vec<Vec2>,
    pub error: Option<&'static str>,
    pub zoom: f32,
    pub jump: Option<usize>,
    pub pages: HashMap<usize, Result<TextureHandle, &'static str>>,
    pending: bool,
    requests: Sender<usize>,
    results: Receiver<Reply>,
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

impl Preview {
    #[cfg(test)]
    pub(crate) fn use_fixture_pages(&mut self, sizes: Vec<Vec2>, texture: TextureHandle) {
        self.pages
            .extend((0..sizes.len()).map(|i| (i, Ok(texture.clone()))));
        self.sizes = sizes;
        self.pending = false;
    }

    pub fn open(path: PathBuf, ctx: Context) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (requests, receive) = mpsc::channel();
        let (publish_to, results) = mpsc::channel();
        let source = path.clone();
        std::thread::spawn(move || {
            let publish = |page| {
                let sent = publish_to.send(page).is_ok();
                if sent {
                    ctx.request_repaint();
                }
                sent
            };
            let pdf = match read_pdf(&source) {
                Ok(pdf) => pdf,
                Err(error) => {
                    publish(Reply::Document(Err(error)));
                    return;
                }
            };
            let sizes = pdf
                .pages()
                .iter()
                .map(|page| {
                    let (w, h) = page.render_dimensions();
                    if valid_size(w, h) {
                        vec2(w, h)
                    } else {
                        vec2(612.0, 792.0)
                    }
                })
                .collect::<Vec<_>>();
            if sizes.is_empty() {
                publish(Reply::Document(Err("This PDF has no readable page.")));
                return;
            }
            if !publish(Reply::Document(Ok(sizes))) {
                return;
            }
            let cache = RenderCache::new();
            let interpreter = InterpreterSettings::default();
            while let Ok(index) = receive.recv() {
                if !publish(Reply::Page(
                    index,
                    render_page(&pdf, &cache, &interpreter, index),
                )) {
                    break;
                }
            }
        });
        Self {
            path,
            name,
            sender: None,
            index: 0,
            sizes: Vec::new(),
            error: None,
            zoom: 1.0,
            jump: None,
            pages: HashMap::new(),
            pending: true,
            requests,
            results,
        }
    }

    pub fn receive(&mut self, ctx: &Context) {
        if !self.pending {
            return;
        }
        let result = match self.results.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Reply::Document(Err("Could not read the PDF.")),
        };
        self.pending = false;
        match result {
            Reply::Document(Ok(sizes)) => self.sizes = sizes,
            Reply::Document(Err(error)) => self.error = Some(error),
            Reply::Page(index, page) => {
                let texture =
                    page.map(|image| ctx.load_texture("pdf-page", image, TextureOptions::LINEAR));
                self.pages.insert(index, texture);
            }
        }
    }

    pub fn request_visible(&mut self, visible: std::ops::Range<usize>) {
        let nearby = visible.start.saturating_sub(1)..(visible.end + 1).min(self.sizes.len());
        self.pages.retain(|index, _| nearby.contains(index));
        if !self.pending
            && let Some(index) = visible
                .chain(nearby)
                .find(|index| !self.pages.contains_key(index))
        {
            self.pending = self.requests.send(index).is_ok();
            if !self.pending {
                self.error = Some("Could not read the PDF.");
            }
        }
    }

    pub fn step(&mut self, offset: isize) {
        let next = self.index.saturating_add_signed(offset);
        if next != self.index && next < self.sizes.len() {
            self.jump = Some(next);
        }
    }
}

fn valid_size(width: f32, height: f32) -> bool {
    width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0
}

fn read_pdf(path: &Path) -> Result<Pdf, &'static str> {
    let file = std::fs::File::open(path).map_err(|_| "Could not read the PDF.")?;
    if file
        .metadata()
        .is_ok_and(|metadata| metadata.len() > MAX_BYTES)
    {
        return Err("This PDF exceeds the 128 MiB preview limit.");
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the PDF.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("This PDF exceeds the 128 MiB preview limit.");
    }
    Pdf::new(bytes).map_err(|_| "This PDF could not be previewed. It may be locked or damaged.")
}

fn render_page<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    interpreter: &InterpreterSettings,
    index: usize,
) -> Result<ColorImage, &'static str> {
    let pages = pdf.pages();
    let page = pages.get(index).ok_or("This PDF has no readable page.")?;
    let (width, height) = page.render_dimensions();
    if !valid_size(width, height) {
        return Err("This PDF page has invalid dimensions.");
    }
    let scale = (MAX_SIDE / width.max(height)).min(4.0);
    let pixmap = hayro::render(
        page,
        cache,
        interpreter,
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let size = [usize::from(pixmap.width()), usize::from(pixmap.height())];
    Ok(ColorImage::from_rgba_premultiplied(
        size,
        pixmap.data_as_u8_slice(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn pdf_pages_are_rendered_locally_and_keep_their_count() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let drawing = "1 0 0 rg 0 0 80 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 100] /Contents 5 0 R >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{drawing}\nendstream",
                drawing.len() + 1
            ),
        ];
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            writeln!(bytes, "{} 0 obj\n{body}\nendobj", index + 1).unwrap();
        }
        let xref = bytes.len();
        writeln!(bytes, "xref\n0 6\n0000000000 65535 f ").unwrap();
        for offset in offsets {
            writeln!(bytes, "{offset:010} 00000 n ").unwrap();
        }
        write!(
            bytes,
            "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .unwrap();
        let pdf = Pdf::new(bytes).expect("valid fixture PDF");
        let cache = RenderCache::new();
        let settings = InterpreterSettings::default();
        let first = render_page(&pdf, &cache, &settings, 0).unwrap();
        let second = render_page(&pdf, &cache, &settings, 1).unwrap();
        assert_eq!(pdf.pages().len(), 2);
        assert_eq!(first.resolution(), [320, 400]);
        assert_eq!(second.resolution(), [800, 400]);
        assert_eq!(first.pixels()[5], egui::Color32::RED);
        assert!(render_page(&pdf, &cache, &settings, 2).is_err());
    }
}
