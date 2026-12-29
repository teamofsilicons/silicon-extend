//! A screenshot named `….webp` leaves this computer as WebP: every pixel the same as in the PNG a
//! driver makes, and less than half its size on real screens. Any other name gets the PNG, because
//! earlier CLIs save what comes under the name their caller chose. The CLI asks for WebP by itself.

use std::io::Cursor;
use std::path::Path;

use extend_driver::Output;
use extend_protocol::model::FileKind;

use crate::drivers::args::{flag_name, safe_file_name};

/// Whether WebP was asked for, by the name given.
fn wants_webp(args: &[String]) -> bool {
    args.iter()
        .filter(|a| flag_name(a).is_none())
        .any(|a| a.to_ascii_lowercase().ends_with(".webp"))
}

/// Turns the pictures of a `screenshot` into WebP if that was asked for. One that can't be
/// (WebP ends at 16383 pixels a side) stays the PNG it is.
pub async fn send_as_webp(command: &str, args: &[String], mut out: Output) -> Output {
    if command != "screenshot" || !wants_webp(args) {
        return out;
    }
    for file in &mut out.files {
        if file.kind != FileKind::Screenshot || file.content_type != "image/png" {
            continue;
        }
        let from = file.path.clone();
        let to = from.with_extension("webp");
        let written = {
            let to = to.clone();
            tokio::task::spawn_blocking(move || {
                let webp = webp_of(&std::fs::read(from).ok()?)?;
                std::fs::write(to, webp).ok()
            })
            .await
        };
        if !matches!(written, Ok(Some(()))) {
            continue;
        }
        let png = std::mem::take(&mut file.name);
        // `shot.webp` was asked for, and the driver wrote `shot.webp.png`.
        let stem = Path::new(&png).with_extension("");
        file.name = match stem.extension() {
            Some(e) if e.eq_ignore_ascii_case("webp") => stem,
            _ => stem.with_added_extension("webp"),
        }
        .to_string_lossy()
        .into_owned();
        file.path = to;
        file.content_type = "image/webp".into();
        out.text = out.text.map(|t| t.replace(&png, &file.name));
        rename(&mut out.output, &png, &file.name);
    }
    out
}

/// The answer names the file in a few places (`path`, `name`); each gets the new name.
fn rename(value: &mut serde_json::Value, from: &str, to: &str) {
    match value {
        serde_json::Value::String(s) if s.ends_with(from) => s.replace_range(s.len() - from.len().., to),
        serde_json::Value::Array(items) => items.iter_mut().for_each(|v| rename(v, from, to)),
        serde_json::Value::Object(map) => map.values_mut().for_each(|v| rename(v, from, to)),
        _ => {}
    }
}

/// A WebP picture sent along for `diff screenshot` becomes the PNG the device engine compares. It
/// keeps its name, which is how the command refers to it.
pub async fn accept_webp(command: &str, attachment: &Path) {
    if command != "diff"
        || !safe_file_name(&attachment.to_string_lossy(), "")
            .to_ascii_lowercase()
            .ends_with(".webp")
    {
        return;
    }
    let path = attachment.to_owned();
    let _ = tokio::task::spawn_blocking(move || {
        let png = png_of(&std::fs::read(&path).ok()?)?;
        std::fs::write(&path, png).ok()
    })
    .await;
}

/// The most pixels a side of a WebP picture can have.
const WEBP_SIDE: u32 = 16_383;

struct Pixels {
    data: Vec<u8>,
    width: u32,
    height: u32,
    alpha: bool,
}

fn webp_of(png: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    // The encoder for Windows would go one further, and libwebp, which most programs open WebP with, couldn't read it.
    if reader.info().width.max(reader.info().height) > WEBP_SIDE {
        return None;
    }
    let mut data = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut data).ok()?;
    data.truncate(frame.buffer_size());
    let alpha = match frame.color_type {
        png::ColorType::Rgb => false,
        png::ColorType::Rgba => true,
        _ => return None,
    };
    encode(&Pixels {
        data,
        width: frame.width,
        height: frame.height,
        alpha,
    })
}

/// Lossless, so small text stays as sharp as it was.
#[cfg(not(windows))]
fn encode(p: &Pixels) -> Option<Vec<u8>> {
    let layout = if p.alpha {
        webp::PixelLayout::Rgba
    } else {
        webp::PixelLayout::Rgb
    };
    let made = webp::Encoder::new(&p.data, layout, p.width, p.height).encode_simple(true, 50.0);
    made.ok().map(|webp| webp.to_vec())
}

/// Lossless too, with an encoder in Rust: libwebp is C, which the Windows build does without.
#[cfg(windows)]
fn encode(p: &Pixels) -> Option<Vec<u8>> {
    let color = if p.alpha {
        image_webp::ColorType::Rgba8
    } else {
        image_webp::ColorType::Rgb8
    };
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out)
        .encode(&p.data, p.width, p.height, color)
        .ok()?;
    Some(out)
}

fn png_of(webp: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(webp)).ok()?;
    let mut data = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut data).ok()?;
    let (width, height) = decoder.dimensions();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(if decoder.has_alpha() {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&data).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use extend_driver::LocalFile;
    use serde_json::json;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|i| [(i % 7) as u8 * 30, (i / width) as u8, 200])
            .collect();
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        out
    }

    fn pixels(png: &[u8]) -> Vec<u8> {
        let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        data
    }

    /// What a driver answers for `screenshot <args>`, passed on.
    async fn sent(args: &[&str], name: &str, picture: &[u8]) -> (Output, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, picture).unwrap();
        let out = Output::ok(json!({"path": path, "width": 40}), format!("{name} (40x20)")).with_file(LocalFile {
            path,
            name: name.into(),
            content_type: "image/png".into(),
            kind: FileKind::Screenshot,
        });
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let out = send_as_webp("screenshot", &args, out).await;
        let bytes = std::fs::read(&out.files[0].path).unwrap();
        (out, bytes)
    }

    #[tokio::test]
    async fn a_screenshot_is_the_same_picture_as_webp() {
        let original = png(40, 20);
        for (args, made, name) in [
            (&["screenshot.webp"][..], "screenshot.webp.png", "screenshot.webp"),
            (&["home.webp", "--scale", "0.5"], "home.webp.png", "home.webp"),
        ] {
            let (out, bytes) = sent(args, made, &original).await;
            assert_eq!(
                (out.files[0].name.as_str(), out.files[0].content_type.as_str()),
                (name, "image/webp")
            );
            assert_eq!(out.text.as_deref(), Some(format!("{name} (40x20)").as_str()));
            assert!(out.output["path"].as_str().unwrap().ends_with(name), "{}", out.output);
            assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP");
            assert_eq!(pixels(&png_of(&bytes).unwrap()), pixels(&original));
        }
    }

    #[tokio::test]
    async fn a_png_stays_unless_webp_is_asked_for_and_can_hold_it() {
        let original = png(40, 20);
        for (args, name) in [
            (&[][..], "screenshot.png"),
            (&["home"], "home.png"),
            (&["home.PNG"], "home.PNG"),
        ] {
            let (out, bytes) = sent(args, name, &original).await;
            assert_eq!((out.files[0].name.as_str(), &bytes), (name, &original));
        }
        let tall = png(2, 16_384);
        let (out, bytes) = sent(&["tall.webp"], "tall.webp.png", &tall).await;
        assert_eq!((out.files[0].name.as_str(), bytes), ("tall.webp.png", tall));
        assert_eq!(out.files[0].content_type, "image/png");
    }

    #[tokio::test]
    async fn a_webp_baseline_can_be_compared() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("before.webp");
        let original = png(40, 20);
        std::fs::write(&path, webp_of(&original).unwrap()).unwrap();
        accept_webp("fill", &path).await;
        assert!(std::fs::read(&path).unwrap().starts_with(b"RIFF"));
        accept_webp("diff", &path).await;
        assert_eq!(pixels(&std::fs::read(&path).unwrap()), pixels(&original));
    }
}
