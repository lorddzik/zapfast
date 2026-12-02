//! Renders a local PDF one page at a time on a worker thread.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SIDE: f32 = 1800.0;

struct Page {
    count: usize,
    image: ColorImage,
}

pub struct Preview {
    pub name: String,
    pub index: usize,
    pub count: usize,
    pub loading: bool,
    pub error: Option<&'static str>,
    pub texture: Option<TextureHandle>,
    requests: Sender<usize>,
    pages: Receiver<Result<Page, &'static str>>,
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

impl Preview {
    pub fn open(path: PathBuf, ctx: Context) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (requests, receive) = mpsc::channel();
        let (results, pages) = mpsc::channel();
        std::thread::spawn(move || {
            let publish = |page| {
                let sent = results.send(page).is_ok();
                if sent {
                    ctx.request_repaint();
                }
                sent
            };
            let pdf = match read_pdf(&path) {
                Ok(pdf) => pdf,
                Err(error) => {
                    publish(Err(error));
                    return;
                }
            };
            let cache = RenderCache::new();
            let interpreter = InterpreterSettings::default();
            let mut index = 0;
            loop {
                if !publish(render_page(&pdf, &cache, &interpreter, index)) {
                    break;
                }
                let Ok(next) = receive.recv() else { break };
                index = next;
            }
        });
        Self {
            name,
            index: 0,
            count: 0,
            loading: true,
            error: None,
            texture: None,
            requests,
            pages,
        }
    }

    pub fn receive(&mut self, ctx: &Context) {
        if !self.loading {
            return;
        }
        let result = match self.pages.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Could not read the PDF."),
        };
        self.loading = false;
        match result {
            Ok(page) => {
                self.count = page.count;
                self.texture =
                    Some(ctx.load_texture("pdf-page", page.image, TextureOptions::LINEAR));
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn step(&mut self, offset: isize) {
        let next = self.index.saturating_add_signed(offset);
        if !self.loading
            && next != self.index
            && next < self.count
            && self.requests.send(next).is_ok()
        {
            self.index = next;
            self.loading = true;
            self.error = None;
            self.texture = None;
        }
    }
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
) -> Result<Page, &'static str> {
    let pages = pdf.pages();
    let page = pages.get(index).ok_or("This PDF has no readable page.")?;
    let (width, height) = page.render_dimensions();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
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
    Ok(Page {
        count: pages.len(),
        image: ColorImage::from_rgba_premultiplied(size, pixmap.data_as_u8_slice()),
    })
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
        assert_eq!(first.count, 2);
        assert_eq!(first.image.size, [320, 400]);
        assert_eq!(second.image.size, [800, 400]);
        assert_eq!(first.image.pixels[5], egui::Color32::RED);
        assert!(render_page(&pdf, &cache, &settings, 2).is_err());
    }
}
