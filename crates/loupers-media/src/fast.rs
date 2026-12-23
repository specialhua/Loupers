use exif::{Exif, In, Tag};
use image::{metadata::Orientation, DynamicImage};
use loupers_core::catalog::{ext, Info};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read, Seek, SeekFrom},
    path::Path,
};
fn stream(p: &Path) -> Option<BufReader<std::io::Take<File>>> {
    let mut file = File::open(p).ok()?;
    let mut len = file.metadata().ok()?.len();
    if ext(p) == "raf" {
        let mut h = [0u8; 92];
        file.read_exact(&mut h).ok()?;
        if &h[..8] != b"FUJIFILM" {
            return None;
        }
        let off = u32::from_be_bytes(h[84..88].try_into().ok()?) as u64;
        let n = u32::from_be_bytes(h[88..92].try_into().ok()?) as u64;
        if off + n > len || n > 32 << 20 {
            return None;
        }
        file.seek(SeekFrom::Start(off)).ok()?;
        len = n
    }
    Some(BufReader::new(file.take(len)))
}
fn metadata(p: &Path) -> Option<Exif> {
    let mut input = BufReader::new(stream(p)?.take(2 << 20));
    exif::Reader::new().read_from_container(&mut input).ok()
}
pub fn inspect(p: &Path) -> Info {
    let Some(meta) = metadata(p) else {
        return Info::default();
    };
    let text = |tag| {
        meta.get_field(tag, In::PRIMARY)
            .map(|f| {
                f.display_value()
                    .with_unit(&meta)
                    .to_string()
                    .trim_matches('"')
                    .trim()
                    .to_owned()
            })
            .unwrap_or_default()
    };
    let value = |tag| {
        meta.get_field(tag, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            .unwrap_or(0)
    };
    let (mut w, mut h) = (value(Tag::PixelXDimension), value(Tag::PixelYDimension));
    if w == 0 {
        w = value(Tag::ImageWidth);
        h = value(Tag::ImageLength)
    }
    if value(Tag::Orientation) >= 5 {
        std::mem::swap(&mut w, &mut h)
    }
    Info {
        camera: format!("{} {}", text(Tag::Make), text(Tag::Model)),
        lens: text(Tag::LensModel),
        date: text(Tag::DateTimeOriginal),
        resolution: if w > 0 {
            format!("{w} × {h}")
        } else {
            String::new()
        },
        exposure: [
            text(Tag::FocalLength),
            text(Tag::FNumber),
            text(Tag::ExposureTime),
            {
                let iso = text(Tag::PhotographicSensitivity);
                if iso.is_empty() {
                    String::new()
                } else {
                    format!("ISO {iso}")
                }
            },
            text(Tag::ExposureBiasValue),
        ]
        .join("  "),
    }
}
fn orient(img: &mut DynamicImage, e: &Exif) {
    if let Some(o) = e
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .and_then(|v| Orientation::from_exif(v as u8))
    {
        img.apply_orientation(o)
    }
}
pub fn small(p: &Path) -> Option<DynamicImage> {
    if !matches!(ext(p).as_str(), "jpg" | "jpeg" | "raf") {
        return None;
    }
    let e = metadata(p)?;
    let val = |tag| {
        e.get_field(tag, In::THUMBNAIL)?
            .value
            .get_uint(0)
            .map(|v| v as usize)
    };
    let start = val(Tag::JPEGInterchangeFormat)?;
    let len = val(Tag::JPEGInterchangeFormatLength)?;
    let data = e.buf().get(start..start.checked_add(len)?)?;
    let (w, h) = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg)
        .into_dimensions()
        .ok()?;
    if !(160..=1024).contains(&w.max(h)) {
        return None;
    }
    let mut img = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?;
    orient(&mut img, &e);
    Some(img)
}
fn scaled(reader: impl Read, n: u32, o: u8) -> Option<DynamicImage> {
    let mut dec = jpeg_decoder::Decoder::new(reader);
    dec.set_max_decoding_buffer_size(64 << 20);
    let n = u16::try_from(n).ok()?;
    let (w, h) = dec.scale(n, n).ok()?;
    if (w as usize) * (h as usize) > 16_000_000 {
        return None;
    }
    let buf = dec.decode().ok()?;
    let mut img = match dec.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            DynamicImage::ImageRgb8(image::RgbImage::from_raw(w.into(), h.into(), buf)?)
        }
        jpeg_decoder::PixelFormat::L8 => {
            DynamicImage::ImageLuma8(image::GrayImage::from_raw(w.into(), h.into(), buf)?)
        }
        _ => return None,
    };
    if let Some(o) = Orientation::from_exif(o) {
        img.apply_orientation(o)
    } else if let Some(e) = dec
        .exif_data()
        .and_then(|b| exif::Reader::new().read_raw(b.to_vec()).ok())
    {
        orient(&mut img, &e)
    }
    Some(img)
}
pub fn file(p: &Path, n: u32) -> Option<DynamicImage> {
    scaled(stream(p)?, n, 0)
}
pub fn bytes(data: &[u8], n: u32, o: u8) -> Option<DynamicImage> {
    scaled(Cursor::new(data), n, o)
}
