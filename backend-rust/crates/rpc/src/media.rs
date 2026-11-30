//! Image info, SVG sanitisation and thumbnail generation for media uploads
//! (M64).
//!
//! Ports the parts of `app.media.local` and `app.media.svg` that
//! `upload-file-media-object` needs: image dimensions, the 100x100 JPEG
//! thumbnail and the SVG sanitiser. The Java `ImageMagick` pipeline is
//! replaced by the `image` crate. EXIF orientation, ICC profiles and the
//! resource policy are not ported; see `rewrite.md` section 7.162.

use std::io::Cursor;

use errors::Cause;
use image::{ImageFormat, ImageReader};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};

use crate::commands::cause;

/// `[:width 100]` of `thumbnail-options`.
const THUMBNAIL_SIZE: u32 = 100;
/// `[:quality 85]` of `thumbnail-options`.
const THUMBNAIL_QUALITY: u8 = 85;
/// `ImageMagick`'s `MAGICK_AREA_LIMIT` default (`128MP`). The decoder
/// has no policy file, so reject the same area before decoding.
const MAX_IMAGE_PIXELS: u64 = 128 * 1024 * 1024;
/// Default SVG box of `get-basic-info-from-svg`.
const DEFAULT_SVG_SIZE: i64 = 100;

/// One processed upload: the bytes to store plus the row fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessedMedia {
    /// Width in pixels.
    pub width: i64,
    /// Height in pixels.
    pub height: i64,
    /// Content type of `main`. An SVG keeps `image/svg+xml`.
    pub mtype: String,
    /// Original raster bytes, or the sanitised SVG document.
    pub main: Vec<u8>,
    /// JPEG thumbnail; only non-SVG images larger than the thumbnail box get
    /// one.
    pub thumbnail: Option<Vec<u8>>,
}

/// `process-image` of `app.rpc.commands.media`.
///
/// # Errors
///
/// `validation/media-type-mismatch` when raster bytes do not match the
/// declared mime type, `validation/invalid-image` for undecodable or
/// oversized rasters, and `validation/invalid-svg-file` /
/// `validation/unable-to-parse-svg` for a bad SVG.
pub fn process_image(mtype: &str, bytes: &[u8]) -> Result<ProcessedMedia, Cause> {
    if mtype == "image/svg+xml" {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid_svg())?;
        let (main, dimensions) = sanitize_svg(text)?;
        return Ok(ProcessedMedia {
            width: dimensions.width,
            height: dimensions.height,
            mtype: mtype.to_owned(),
            main,
            thumbnail: None,
        });
    }

    let expected = expected_format(mtype).ok_or_else(media_type_mismatch)?;
    let detected = image::guess_format(bytes).map_err(|_| invalid_image())?;
    if detected != expected {
        return Err(media_type_mismatch());
    }

    let mut reader = ImageReader::new(Cursor::new(bytes));
    reader.set_format(expected);
    let (probe_width, probe_height) = reader.into_dimensions().map_err(|_| invalid_image())?;
    if u64::from(probe_width) * u64::from(probe_height) > MAX_IMAGE_PIXELS {
        return Err(cause(
            "restriction",
            "media-image-too-large",
            Some("the uploaded image exceeds the maximum pixel area"),
        ));
    }

    let decoded =
        image::load_from_memory_with_format(bytes, expected).map_err(|_| invalid_image())?;
    let width = decoded.width();
    let height = decoded.height();
    let thumbnail = (width > THUMBNAIL_SIZE || height > THUMBNAIL_SIZE)
        .then(|| jpeg_thumbnail(&decoded))
        .transpose()?;

    Ok(ProcessedMedia {
        width: i64::from(width),
        height: i64::from(height),
        mtype: mtype.to_owned(),
        main: bytes.to_vec(),
        thumbnail,
    })
}

fn expected_format(mtype: &str) -> Option<ImageFormat> {
    match mtype {
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/png" => Some(ImageFormat::Png),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

/// Shrink to at most 100x100 like `-thumbnail 100x100>`: keep the aspect
/// ratio and never upscale.
fn fit_within(width: u32, height: u32) -> (u32, u32) {
    let widest = width.max(height);
    if widest <= THUMBNAIL_SIZE {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(THUMBNAIL_SIZE) / f64::from(widest);
    (rounded_side(width, scale), rounded_side(height, scale))
}

/// Scale one side and round it to whole pixels, never below one.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the caller scales towards at most 100, so the value stays in 1..=100"
)]
fn rounded_side(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale).round() as u32).max(1)
}

fn jpeg_thumbnail(image: &image::DynamicImage) -> Result<Vec<u8>, Cause> {
    let (width, height) = fit_within(image.width(), image.height());
    let rgb = image.to_rgb8();
    let resized = image::imageops::thumbnail(&rgb, width, height);
    let mut bytes = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, THUMBNAIL_QUALITY);
    encoder
        .encode_image(&resized)
        .map_err(|_| invalid_image())?;
    Ok(bytes)
}

fn invalid_image() -> Cause {
    cause(
        "validation",
        "invalid-image",
        Some("the uploaded file is not a valid image"),
    )
}

fn media_type_mismatch() -> Cause {
    cause(
        "validation",
        "media-type-mismatch",
        Some("the uploaded file content does not match its mime type"),
    )
}

fn invalid_svg() -> Cause {
    cause(
        "validation",
        "invalid-svg-file",
        Some("SVG parsing failed during sanitization"),
    )
}

/// `dangerous-tags` of `sanitize-svg-element`, matched on the local name so a
/// prefixed element cannot slip through.
fn dangerous_element(name: &[u8]) -> bool {
    matches!(
        name.to_ascii_lowercase().as_slice(),
        b"script"
            | b"foreignobject"
            | b"set"
            | b"animate"
            | b"animatetransform"
            | b"animatecolor"
            | b"animatemotion"
    )
}

/// `(?i)^on\w+$` plus the `javascript:` check of `sanitize-svg-element`.
fn dangerous_attribute(name: &[u8], value: &[u8]) -> bool {
    let name = name.to_ascii_lowercase();
    if name.starts_with(b"on") {
        return true;
    }
    let local = name.rsplit(|byte| *byte == b':').next().unwrap_or(&name);
    local == b"href"
        && std::str::from_utf8(value).map_or(true, |value| {
            value.trim().to_ascii_lowercase().starts_with("javascript:")
        })
}

/// Sanitise an SVG document and read its dimensions.
///
/// Removes `script`, `foreignObject`, animation elements, `on*` attributes
/// and `javascript:` `href` values, mirroring `app.media.svg`.
///
/// # Errors
///
/// `validation/invalid-svg-file` when the document is not well-formed XML or
/// sanitises to nothing, and `validation/unable-to-parse-svg` when the root
/// element is not `svg`.
pub fn sanitize_svg(text: &str) -> Result<(Vec<u8>, Dimensions), Cause> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut writer = Writer::new(Vec::new());
    let mut skip_depth = 0usize;
    let mut saw_root = false;

    loop {
        let event = reader.read_event().map_err(|_| invalid_svg())?;
        match event {
            Event::Eof => break,
            Event::DocType(_) | Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
            Event::Start(_) if skip_depth > 0 => skip_depth += 1,
            Event::End(_) if skip_depth > 0 => skip_depth -= 1,
            Event::Start(start) => {
                if dangerous_element(start.name().as_ref()) {
                    skip_depth = 1;
                    continue;
                }
                saw_root = true;
                writer
                    .write_event(Event::Start(clean_start(&start)?))
                    .map_err(|_| invalid_svg())?;
            }
            Event::Empty(start) => {
                if dangerous_element(start.name().as_ref()) {
                    continue;
                }
                saw_root = true;
                writer
                    .write_event(Event::Empty(clean_start(&start)?))
                    .map_err(|_| invalid_svg())?;
            }
            Event::Text(text) => {
                writer
                    .write_event(Event::Text(text))
                    .map_err(|_| invalid_svg())?;
            }
            Event::CData(text) => {
                writer
                    .write_event(Event::CData(text))
                    .map_err(|_| invalid_svg())?;
            }
            other => {
                writer.write_event(other).map_err(|_| invalid_svg())?;
            }
        }
    }

    if !saw_root {
        return Err(cause(
            "validation",
            "invalid-svg-file",
            Some("SVG sanitization produced no output"),
        ));
    }

    let sanitized = writer.into_inner();
    let dimensions = svg_dimensions(&sanitized)?;
    Ok((sanitized, dimensions))
}

fn clean_start(start: &BytesStart<'_>) -> Result<BytesStart<'static>, Cause> {
    let name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    let mut clean = BytesStart::new(name);
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| invalid_svg())?;
        if dangerous_attribute(attribute.key.as_ref(), attribute.value.as_ref()) {
            continue;
        }
        let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
        let value = String::from_utf8_lossy(attribute.value.as_ref()).into_owned();
        clean.push_attribute((key.as_str(), value.as_str()));
    }
    // `BytesStart::new` and `push_attribute` only borrow the locals above, so
    // the result must own its bytes before they go out of scope.
    Ok(clean.into_owned())
}

/// Width and height read from the root `<svg>` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dimensions {
    /// Width in pixels.
    pub width: i64,
    /// Height in pixels.
    pub height: i64,
}

fn svg_dimensions(bytes: &[u8]) -> Result<Dimensions, Cause> {
    let text = std::str::from_utf8(bytes).map_err(|_| invalid_svg())?;
    let mut reader = Reader::from_str(text);
    loop {
        let event = reader.read_event().map_err(|_| invalid_svg())?;
        let root = match event {
            Event::Start(ref start) | Event::Empty(ref start) => start.clone(),
            Event::Eof => break,
            _ => continue,
        };
        if root.local_name().as_ref() != b"svg" {
            return Err(cause(
                "validation",
                "unable-to-parse-svg",
                Some("uploaded svg has invalid content"),
            ));
        }
        return read_svg_size(&root);
    }
    Err(cause(
        "validation",
        "invalid-svg-file",
        Some("SVG sanitization produced no output"),
    ))
}

fn read_svg_size(root: &BytesStart<'_>) -> Result<Dimensions, Cause> {
    let mut width = None;
    let mut height = None;
    let mut view_box = None;
    for attribute in root.attributes() {
        let attribute = attribute.map_err(|_| invalid_svg())?;
        match attribute.key.as_ref() {
            b"width" => width = parse_number(attribute.value.as_ref()),
            b"height" => height = parse_number(attribute.value.as_ref()),
            b"viewBox" | b"viewbox" => {
                view_box = parse_view_box(attribute.value.as_ref());
            }
            _ => {}
        }
    }
    if let (Some(width), Some(height)) = (width, height) {
        return Ok(Dimensions {
            width: whole_pixels(width),
            height: whole_pixels(height),
        });
    }
    if let Some((width, height)) = view_box {
        return Ok(Dimensions {
            width: whole_pixels(width),
            height: whole_pixels(height),
        });
    }
    Ok(Dimensions {
        width: DEFAULT_SVG_SIZE,
        height: DEFAULT_SVG_SIZE,
    })
}

/// `(int width)` of `get-basic-info-from-svg`: truncate to whole pixels.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the Clojure reference truncates the parsed length with `int`"
)]
fn whole_pixels(value: f64) -> i64 {
    value as i64
}

fn parse_number(value: &[u8]) -> Option<f64> {
    std::str::from_utf8(value).ok()?.trim().parse().ok()
}

fn parse_view_box(value: &[u8]) -> Option<(f64, f64)> {
    let text = std::str::from_utf8(value).ok()?;
    let parts: Vec<f64> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [_, _, width, height] => Some((*width, *height)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([channel(x), channel(y), 128])
        });
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("png");
        bytes
    }

    fn channel(value: u32) -> u8 {
        u8::try_from(value % 256).expect("modulo 256 fits a byte")
    }

    #[test]
    fn small_raster_has_no_thumbnail() {
        let media = process_image("image/png", &png(20, 10)).expect("png");
        assert_eq!((media.width, media.height), (20, 10));
        assert_eq!(media.mtype, "image/png");
        assert!(media.thumbnail.is_none());
    }

    #[test]
    fn large_raster_gets_a_100_box_jpeg() {
        let media = process_image("image/png", &png(400, 200)).expect("png");
        assert_eq!((media.width, media.height), (400, 200));
        let thumbnail = media.thumbnail.expect("thumbnail");
        let decoded = image::load_from_memory_with_format(&thumbnail, ImageFormat::Jpeg)
            .expect("jpeg thumbnail");
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
    }

    #[test]
    fn mime_type_must_match_the_bytes() {
        let error = process_image("image/jpeg", &png(4, 4)).expect_err("mismatch");
        let data = error.data().expect("error data");
        assert_eq!(
            data.get_kw("code")
                .and_then(crate::transit::Value::as_keyword),
            Some("media-type-mismatch")
        );
    }

    #[test]
    fn svg_is_sanitised_and_measured_from_viewbox() {
        let svg = r#"<svg viewBox="0 0 320 240"><script>alert(1)</script><rect width="10" height="10" onclick="x()"/><a href="javascript:alert(1)"><circle r="2"/></a></svg>"#;
        let (bytes, dimensions) = sanitize_svg(svg).expect("svg");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(!text.contains("script"));
        assert!(!text.contains("onclick"));
        assert!(!text.contains("javascript:"));
        assert!(text.contains("<rect"));
        assert!(text.contains("<circle"));
        assert_eq!(
            dimensions,
            Dimensions {
                width: 320,
                height: 240
            }
        );
    }

    #[test]
    fn svg_defaults_to_100_and_rejects_non_svg_roots() {
        let (_, dimensions) = sanitize_svg("<svg><rect/></svg>").expect("svg");
        assert_eq!(
            dimensions,
            Dimensions {
                width: 100,
                height: 100
            }
        );
        assert!(sanitize_svg("<html/>").is_err());
        assert!(sanitize_svg("not xml").is_err());
    }
}
