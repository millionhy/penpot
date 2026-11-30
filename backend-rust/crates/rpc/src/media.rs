//! Image info, SVG sanitisation and thumbnail generation for media uploads
//! (M64), plus the bounded remote download of
//! `create-file-media-object-from-url` (M65).
//!
//! Ports the parts of `app.media.local` and `app.media.svg` that
//! `upload-file-media-object` needs: image dimensions, the 100x100 JPEG
//! thumbnail and the SVG sanitiser. The Java `ImageMagick` pipeline is
//! replaced by the `image` crate. EXIF orientation, ICC profiles and the
//! resource policy are not ported; see `rewrite.md` section 7.162.
//!
//! M65 adds `download-image`: the status, `content-length`, `content-type`
//! and body checks of `app.media`, the per-hop SSRF validation of
//! `app.http.client`, and `app.media.sanitize/truncate-after-eof`.

use std::io::Cursor;
use std::time::Duration;

use errors::Cause;
use httpclient::{BinaryTransport, FetchRequest, TransportError};
use image::{ImageFormat, ImageReader};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, Writer};

use crate::commands::cause;

/// `cm/image-types`, the accepted image media types.
pub const IMAGE_TYPES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/svg+xml",
];

/// `:max-redirects 3` of `media/download-image`.
const MAX_REDIRECTS: usize = 3;
/// `default-request-timeout` of `app.http.client`, applied per hop.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// `[:width 100]` of `thumbnail-options`.
const THUMBNAIL_SIZE: u32 = 100;
/// `:profile-thumbnail` width and height.
const PROFILE_PHOTO_SIZE: u32 = 256;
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

/// One downloaded and trimmed image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedImage {
    /// `content-type` of the response, already checked against
    /// [`IMAGE_TYPES`].
    pub mtype: String,
    /// Body bytes, cut at `content-length` and at the format's EOF marker.
    pub bytes: Vec<u8>,
}

/// `media/download-image` of `app.media`.
///
/// Follows at most three redirects, revalidating every hop against the SSRF
/// policy of the transport, then requires a 2xx status, a `content-length`
/// no larger than `max_file_size`, and a `content-type` from
/// [`IMAGE_TYPES`]. The body is cut at `content-length` and, for raster
/// formats, at the last EOF marker so appended data is dropped.
///
/// # Errors
///
/// `validation/ssrf-blocked-target` for a refused target, including a
/// redirect target; `validation/unable-to-download-image` for an unexpected
/// status or a transport failure; `validation/unknown-size` for a missing or
/// unparsable `content-length`; `validation/media-type-not-allowed` for a
/// missing or unknown `content-type`; `restriction/media-max-file-size-reached`
/// for an oversized image; `internal/mismatch-write-size` when the body is
/// shorter than `content-length`; and `validation/invalid-image` when a
/// raster image has no EOF marker.
pub async fn download_image(
    transport: &dyn BinaryTransport,
    uri: &str,
    max_file_size: usize,
) -> Result<DownloadedImage, Cause> {
    let response = transport
        .fetch(FetchRequest {
            uri: uri.to_owned(),
            timeout: DOWNLOAD_TIMEOUT,
            max_redirects: MAX_REDIRECTS,
            max_body: max_file_size,
        })
        .await
        .map_err(|error| download_failed(uri, &error))?;

    if !(200..=299).contains(&response.status) {
        return Err(cause(
            "validation",
            "unable-to-download-image",
            Some(&format!(
                "unable to download image from '{uri}': unexpected status code {}",
                response.status
            )),
        ));
    }

    let Some(size) = response
        .header("content-length")
        .and_then(|value| value.trim().parse::<usize>().ok())
    else {
        return Err(cause(
            "validation",
            "unknown-size",
            Some("seems like the url points to resource with unknown size"),
        ));
    };
    let Some(mtype) = response.header("content-type").map(str::to_owned) else {
        return Err(media_type_not_allowed());
    };
    if !IMAGE_TYPES.contains(&mtype.as_str()) {
        return Err(media_type_not_allowed());
    }
    if size > max_file_size {
        return Err(cause(
            "restriction",
            "media-max-file-size-reached",
            Some("the uploaded file is larger than media-max-file-size"),
        ));
    }
    if response.body.len() < size {
        return Err(cause(
            "internal",
            "mismatch-write-size",
            Some("unexpected state: unable to write to file"),
        ));
    }

    let mut bytes = response.body;
    bytes.truncate(size);
    Ok(DownloadedImage {
        bytes: truncate_after_eof(&mtype, &bytes)?,
        mtype,
    })
}

fn download_failed(uri: &str, error: &TransportError) -> Cause {
    match error {
        TransportError::Blocked(hint) => cause("validation", "ssrf-blocked-target", Some(hint)),
        TransportError::Timeout => cause(
            "validation",
            "unable-to-download-image",
            Some(&format!(
                "unable to download image from '{uri}': request timeout"
            )),
        ),
        TransportError::Connect => cause(
            "validation",
            "unable-to-download-image",
            Some(&format!(
                "unable to download image from '{uri}': connection refused or host unreachable"
            )),
        ),
        TransportError::InvalidUri => cause(
            "validation",
            "unable-to-download-image",
            Some(&format!(
                "unable to download image from '{uri}': invalid uri"
            )),
        ),
        TransportError::Tls | TransportError::Other(_) => cause(
            "validation",
            "unable-to-download-image",
            Some(&format!("unable to download image from '{uri}': I/O error")),
        ),
    }
}

/// `sanitize/truncate-after-eof`: cut the bytes after the format's EOF marker.
///
/// Only PNG, JPEG, GIF and WebP carry a marker; any other type (SVG) and an
/// empty body pass through unchanged.
///
/// # Errors
///
/// `validation/invalid-image` when a raster image has no readable EOF marker.
pub fn truncate_after_eof(mtype: &str, bytes: &[u8]) -> Result<Vec<u8>, Cause> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let Some(end) = eof_offset(mtype, bytes)? else {
        return Ok(bytes.to_vec());
    };
    Ok(bytes[..end.min(bytes.len())].to_vec())
}

fn eof_offset(mtype: &str, bytes: &[u8]) -> Result<Option<usize>, Cause> {
    match mtype {
        "image/png" => png_end(bytes).map(Some),
        "image/jpeg" => jpeg_end(bytes).map(Some),
        "image/gif" => gif_end(bytes).map(Some),
        "image/webp" => Ok(webp_end(bytes)),
        _ => Ok(None),
    }
}

/// End of the last PNG `IEND` chunk, twelve bytes after its length field.
fn png_end(bytes: &[u8]) -> Result<usize, Cause> {
    if bytes.len() > 8 {
        if let Some(index) = rfind(bytes, b"IEND") {
            if let Some(start) = index.checked_sub(4) {
                let end = start + 12;
                if end <= bytes.len() {
                    let length = u32::from_be_bytes([
                        bytes[start],
                        bytes[start + 1],
                        bytes[start + 2],
                        bytes[start + 3],
                    ]);
                    if length == 0 {
                        return Ok(end);
                    }
                }
            }
        }
    }
    Err(eof_marker_missing())
}

/// Two bytes after the last JPEG `FFD9` end-of-image marker.
fn jpeg_end(bytes: &[u8]) -> Result<usize, Cause> {
    if bytes.len() > 2 {
        if let Some(index) = rfind(bytes, &[0xff, 0xd9]) {
            return Ok(index + 2);
        }
    }
    Err(eof_marker_missing())
}

/// One byte after the last GIF trailer byte.
fn gif_end(bytes: &[u8]) -> Result<usize, Cause> {
    rfind(bytes, &[0x3b])
        .map(|index| index + 1)
        .ok_or_else(eof_marker_missing)
}

/// End of the RIFF chunk declared in the WebP header.
///
/// A missing `RIFF`/`WEBP` magic returns `None`, like the reference; a
/// declared end past the body is clamped to the body length instead of
/// pretending the file grew.
fn webp_end(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let end = usize::try_from(declared)
        .unwrap_or(usize::MAX)
        .saturating_add(8);
    Some(end.min(bytes.len()))
}

/// Position of the last occurrence of `needle`, scanning backwards.
fn rfind(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > bytes.len() {
        return None;
    }
    (0..=bytes.len() - needle.len())
        .rev()
        .find(|start| &bytes[*start..*start + needle.len()] == needle)
}

fn eof_marker_missing() -> Cause {
    cause(
        "validation",
        "invalid-image",
        Some("image format EOF marker not found"),
    )
}

fn media_type_not_allowed() -> Cause {
    cause(
        "validation",
        "media-type-not-allowed",
        Some("the uploaded media type is not allowed"),
    )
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

/// Render the 256x256 profile avatar like `:profile-thumbnail`:
/// `-thumbnail 256x256^` scales to cover, then `-extent` crops the center.
///
/// # Errors
///
/// Fails when `bytes` is not a decodable image of `mtype`.
pub fn profile_thumbnail(bytes: &[u8], mtype: &str) -> Result<Vec<u8>, Cause> {
    let Some(format) = expected_format(mtype) else {
        return Err(invalid_image());
    };
    let decoded =
        image::load_from_memory_with_format(bytes, format).map_err(|_| invalid_image())?;
    let width = decoded.width().max(1);
    let height = decoded.height().max(1);
    let shortest = width.min(height);
    let scale = f64::from(PROFILE_PHOTO_SIZE) / f64::from(shortest);
    let target_width = profile_side(width, scale);
    let target_height = profile_side(height, scale);
    let rgb = decoded.to_rgb8();
    let resized = image::imageops::resize(
        &rgb,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    let left = (target_width - PROFILE_PHOTO_SIZE) / 2;
    let top = (target_height - PROFILE_PHOTO_SIZE) / 2;
    let cropped =
        image::imageops::crop_imm(&resized, left, top, PROFILE_PHOTO_SIZE, PROFILE_PHOTO_SIZE)
            .to_image();
    let mut out = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, THUMBNAIL_QUALITY);
    encoder
        .encode_image(&cropped)
        .map_err(|_| invalid_image())?;
    Ok(out)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the shortest side scales to 256, so the value stays in 256.."
)]
fn profile_side(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale).round() as u32).max(PROFILE_PHOTO_SIZE)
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
    fn profile_photo_is_cropped_to_a_256_square_jpeg() {
        for (width, height) in [(400, 300), (120, 480), (256, 256)] {
            let thumbnail = profile_thumbnail(&png(width, height), "image/png").expect("avatar");
            let decoded = image::load_from_memory_with_format(&thumbnail, ImageFormat::Jpeg)
                .expect("jpeg avatar");
            assert_eq!(
                (decoded.width(), decoded.height()),
                (256, 256),
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn profile_photo_rejects_unknown_and_undecodable_input() {
        let error = profile_thumbnail(b"<svg/>", "image/svg+xml").expect_err("svg");
        let data = error.data().expect("error data");
        assert_eq!(
            data.get_kw("code")
                .and_then(crate::transit::Value::as_keyword),
            Some("invalid-image")
        );
        assert!(profile_thumbnail(b"not an image", "image/png").is_err());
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

    #[test]
    fn png_and_jpeg_are_cut_at_their_eof_markers() {
        let png = png(4, 4);
        let mut with_junk = png.clone();
        with_junk.extend_from_slice(b"junk after the end chunk");
        assert_eq!(
            truncate_after_eof("image/png", &with_junk).expect("png"),
            png
        );

        let jpeg = jpeg(8, 8);
        let mut with_junk = jpeg.clone();
        with_junk.extend_from_slice(b"junk after the end marker");
        assert_eq!(
            truncate_after_eof("image/jpeg", &with_junk).expect("jpeg"),
            jpeg
        );
    }

    #[test]
    fn gif_and_webp_use_their_trailer_and_riff_size() {
        let gif = vec![0x47, 0x49, 0x46, 0x3b];
        let mut with_junk = gif.clone();
        with_junk.extend_from_slice(b"junk");
        assert_eq!(
            truncate_after_eof("image/gif", &with_junk).expect("gif"),
            gif
        );

        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&8_u32.to_le_bytes());
        webp.extend_from_slice(b"WEBPVP8 ");
        assert_eq!(webp.len(), 16);
        let mut with_junk = webp.clone();
        with_junk.extend_from_slice(b"junk");
        assert_eq!(
            truncate_after_eof("image/webp", &with_junk).expect("webp"),
            webp
        );
    }

    #[test]
    fn svg_and_empty_bodies_pass_through_and_missing_markers_fail() {
        assert_eq!(
            truncate_after_eof("image/svg+xml", b"<svg/>").expect("svg"),
            b"<svg/>"
        );
        assert!(truncate_after_eof("image/png", b"")
            .expect("empty")
            .is_empty());

        let error = truncate_after_eof("image/png", b"no marker here").expect_err("missing");
        let data = error.data().expect("error data");
        assert_eq!(
            data.get_kw("code")
                .and_then(crate::transit::Value::as_keyword),
            Some("invalid-image")
        );
    }

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([channel(x), channel(y), 32])
        });
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("jpeg");
        bytes
    }
}
