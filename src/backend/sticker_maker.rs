//! Makes square WebP stickers from a picture or a short video clip.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::StickerCrop;

/// WhatsApp's sticker side, in pixels.
pub const SIDE: u32 = 512;
/// WhatsApp rejects still stickers larger than this.
const LIMIT: usize = 100 * 1024;
const ANIMATED_LIMIT: usize = 500 * 1024;
pub const VIDEO_LIMIT: Duration = Duration::from_secs(10);

pub(super) fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["mp4", "m4v", "mov"]
                .iter()
                .any(|video| ext.eq_ignore_ascii_case(video))
        })
}

/// The oriented, bounded first frame that the crop editor uses.
pub(super) fn inspect_file(
    path: &Path,
    previews: &Path,
) -> Result<crate::model::StickerSource, String> {
    let (width, height, transparent, video_preview) = if is_video(path) {
        let mut poster = None;
        crate::video::sticker_frames(path, SIDE, VIDEO_LIMIT, |_, frame| {
            poster = Some(frame);
            false
        })
        .map_err(|error| format!("Choose an H.264 video: {error}"))?;
        let image = rgba(poster.ok_or("Could not read a frame from this video")?);
        let hash = super::sticker_store::content_hash(image.as_raw());
        std::fs::create_dir_all(previews).map_err(|error| error.to_string())?;
        let preview = previews.join(format!("{}x{}-{hash}.png", image.width(), image.height()));
        image.save(&preview).map_err(|error| error.to_string())?;
        (image.width(), image.height(), false, Some(preview))
    } else {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let (width, height, transparent) = inspect(&bytes)?;
        (width, height, transparent, None)
    };
    Ok(crate::model::StickerSource {
        path: path.to_owned(),
        width,
        height,
        transparent,
        video_preview,
    })
}

/// A picture's size and whether it has any transparent pixel.
pub fn inspect(bytes: &[u8]) -> Result<(u32, u32, bool), String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("This picture could not be read: {error}"))?;
    let transparent =
        picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] < 255);
    Ok((picture.width(), picture.height(), transparent))
}

/// Makes the sticker. Without `transparent`, see-through areas become white.
pub fn make(
    bytes: &[u8],
    crop: StickerCrop,
    transparent: bool,
    emojis: &[String],
) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("This picture could not be read: {error}"))?
        .to_rgba8();
    let crop = crop.clamped(picture.width(), picture.height());
    let square =
        image::imageops::crop_imm(&picture, crop.x, crop.y, crop.side, crop.side).to_image();
    let mut sticker =
        image::imageops::resize(&square, SIDE, SIDE, image::imageops::FilterType::Lanczos3);
    if !transparent {
        for pixel in sticker.pixels_mut() {
            let alpha = f32::from(pixel[3]) / 255.0;
            for channel in 0..3 {
                pixel[channel] =
                    (f32::from(pixel[channel]) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
            }
            pixel[3] = 255;
        }
    }
    let webp = encode(&sticker)?;
    Ok(with_metadata(webp, emojis, None))
}

fn with_metadata(webp: Vec<u8>, emojis: &[String], sound: Option<&[u8]>) -> Vec<u8> {
    let info = crate::sticker_meta::StickerInfo {
        // Identical frames can come from clips with different sound tracks.
        pack_id: sound.map_or_else(
            || "zapfast".to_owned(),
            |audio| format!("zapfast-{}", super::sticker_store::content_hash(audio)),
        ),
        pack_name: "ZapFast".to_owned(),
        emojis: emojis.to_vec(),
        ..Default::default()
    };
    crate::sticker_meta::write(&webp, &info).unwrap_or(webp)
}

fn rgba(frame: egui::ColorImage) -> image::RgbaImage {
    let [width, height] = frame.resolution();
    let bytes = frame
        .pixels()
        .iter()
        .flat_map(|color| color.to_srgba_unmultiplied())
        .collect();
    image::RgbaImage::from_vec(width as u32, height as u32, bytes)
        .expect("decoded video frame has one color per pixel")
}

fn make_video(
    path: &Path,
    crop: StickerCrop,
    emojis: &[String],
) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let mut frames = Vec::new();
    let mut next = Duration::ZERO;
    let end = crate::video::sticker_frames(path, SIDE, VIDEO_LIMIT, |at, image| {
        if at >= next {
            next = at + Duration::from_millis(90);
            let picture = rgba(image);
            let crop = crop.clamped(picture.width(), picture.height());
            let square = image::imageops::crop_imm(&picture, crop.x, crop.y, crop.side, crop.side);
            frames.push((
                at.as_millis() as i32,
                image::imageops::resize(
                    &*square,
                    SIDE,
                    SIDE,
                    image::imageops::FilterType::Triangle,
                ),
            ));
        }
        true
    })?;
    let Some((first, _)) = frames.first_mut() else {
        return Err("Could not read a frame from this video".to_owned());
    };
    *first = 0;
    let sound = crate::video::sticker_sound(path, end)?;
    for (stride, quality) in [(1, 70.0), (1, 38.0), (2, 30.0), (3, 15.0)] {
        use webp_animation::prelude::*;
        let mut encoder = Encoder::new_with_options(
            (SIDE, SIDE),
            EncoderOptions {
                encoding_config: Some(EncodingConfig {
                    quality,
                    encoding_type: EncodingType::Lossy(LossyEncodingConfig::default()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .map_err(|error| error.to_string())?;
        for (at, frame) in frames.iter().step_by(stride) {
            encoder
                .add_frame(frame.as_raw(), *at)
                .map_err(|error| error.to_string())?;
        }
        let data = encoder
            .finalize((end.as_millis() as i32).max(1))
            .map_err(|error| error.to_string())?;
        let webp = with_metadata(data.to_vec(), emojis, sound.as_deref());
        if webp.len() <= ANIMATED_LIMIT {
            return Ok((webp, sound));
        }
    }
    Err("This video could not fit within the 500 KB animated sticker limit".to_owned())
}

pub(super) fn save(
    source: &Path,
    crop: StickerCrop,
    transparent: bool,
    emojis: &[String],
    made: &Path,
    sounds: &Path,
) -> Result<PathBuf, String> {
    let (webp, sound) = if is_video(source) {
        make_video(source, crop, emojis)?
    } else {
        let input = std::fs::read(source).map_err(|error| error.to_string())?;
        (make(&input, crop, transparent, emojis)?, None)
    };
    let hash = super::sticker_store::content_hash(&webp);
    if let Some(sound) = sound {
        write_file(sounds, &format!("{hash}.ogg"), &sound)?;
    }
    write_file(made, &format!("{hash}.webp"), &webp)
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write as _;

    let write = || {
        std::fs::create_dir_all(dir)?;
        let mut staging = tempfile::NamedTempFile::new_in(dir)?;
        staging.write_all(bytes)?;
        let destination = dir.join(name);
        staging.persist(&destination)?;
        Ok::<_, std::io::Error>(destination)
    };
    write().map_err(|error| error.to_string())
}

/// A lossy still WebP, lowering quality until it fits WhatsApp's limit.
fn encode(sticker: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut smallest = Vec::new();
    for quality in [85.0, 70.0, 55.0, 40.0, 25.0] {
        let webp = encode_at(sticker, quality)?;
        if webp.len() <= LIMIT {
            return Ok(webp);
        }
        smallest = webp;
    }
    Ok(smallest)
}

/// One pass of libwebp's simple lossy encoder, which keeps the alpha channel.
fn encode_at(sticker: &image::RgbaImage, quality: f32) -> Result<Vec<u8>, String> {
    let (width, height) = sticker.dimensions();
    let mut output: *mut u8 = std::ptr::null_mut();
    // SAFETY: the buffer holds width * height RGBA pixels with a stride of
    // width * 4, and libwebp allocates `output`, which is copied out and
    // released with WebPFree before returning.
    let bytes = unsafe {
        let size = libwebp_sys::WebPEncodeRGBA(
            sticker.as_raw().as_ptr(),
            width as i32,
            height as i32,
            (width * 4) as i32,
            quality,
            &mut output,
        );
        if output.is_null() {
            return Err("Could not encode the sticker".to_owned());
        }
        let bytes = std::slice::from_raw_parts(output, size).to_vec();
        libwebp_sys::WebPFree(output.cast());
        bytes
    };
    if bytes.is_empty() {
        return Err("Could not encode the sticker".to_owned());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_becomes_an_animated_sticker_with_its_original_audio() {
        let source = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/video/sample.mp4"
        ));
        let dir = tempfile::tempdir().unwrap();
        let picture = inspect_file(source, &dir.path().join("previews")).unwrap();
        assert!(picture.video_preview.unwrap().is_file());
        let sounds = dir.path().join("sounds");
        let sticker = save(
            source,
            StickerCrop::centered(picture.width, picture.height),
            false,
            &["🎨".to_owned()],
            dir.path(),
            &sounds,
        )
        .unwrap();
        let bytes = std::fs::read(&sticker).unwrap();
        let animation = webp_animation::Decoder::new(&bytes).unwrap();
        assert_eq!(animation.dimensions(), (SIDE, SIDE));
        assert!(animation.into_iter().count() > 1);
        assert!(bytes.len() <= ANIMATED_LIMIT);
        assert_eq!(crate::sticker_meta::emojis(&bytes), vec!["🎨"]);
        let audio = sounds
            .join(sticker.file_name().unwrap())
            .with_extension("ogg");
        let samples = crate::voice::decode(&std::fs::read(audio).unwrap()).unwrap();
        assert!(samples.iter().any(|sample| sample.abs() > 0.01));
        assert!(samples.len() <= VIDEO_LIMIT.as_secs() as usize * crate::voice::RATE as usize);
    }

    fn png(width: u32, height: u32, see_through: bool) -> Vec<u8> {
        use image::ImageEncoder;
        let picture = image::RgbaImage::from_fn(width, height, |x, _| {
            let alpha = if see_through && x < width / 2 { 0 } else { 255 };
            image::Rgba([200, (x % 256) as u8, 40, alpha])
        });
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(&picture, width, height, image::ExtendedColorType::Rgba8)
            .expect("encodes");
        bytes
    }

    #[test]
    fn a_picture_becomes_a_still_512_pixel_sticker_with_its_emojis() {
        let source = png(800, 600, true);
        assert_eq!(inspect(&source).expect("reads"), (800, 600, true));
        let crop = StickerCrop::centered(800, 600);
        assert_eq!((crop.x, crop.y, crop.side), (100, 0, 600));
        let sticker = make(&source, crop, true, &["🎨".to_owned()]).expect("makes");
        assert!(sticker.len() <= LIMIT);
        let decoder =
            image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&sticker)).expect("webp");
        assert!(!decoder.has_animation(), "a still sticker");
        let picture = image::load_from_memory(&sticker)
            .expect("decodes")
            .to_rgba8();
        assert_eq!(picture.dimensions(), (SIDE, SIDE));
        assert!(
            picture.get_pixel(5, 256)[3] < 16,
            "the see-through half stays"
        );
        assert_eq!(crate::sticker_meta::emojis(&sticker), vec!["🎨"]);
    }

    #[test]
    fn without_transparency_the_background_turns_white() {
        let source = png(64, 64, true);
        let sticker = make(&source, StickerCrop::centered(64, 64), false, &[]).expect("makes");
        let picture = image::load_from_memory(&sticker)
            .expect("decodes")
            .to_rgba8();
        let corner = picture.get_pixel(5, 256);
        assert_eq!(corner[3], 255);
        assert!(corner[0] > 240 && corner[1] > 240 && corner[2] > 240);
        assert!(!inspect(&png(8, 8, false)).expect("reads").2);
    }
}
