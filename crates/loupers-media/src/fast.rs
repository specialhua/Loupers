use exif::{Exif, In, Tag, Value};
use image::{metadata::Orientation, DynamicImage};
use loupers_core::catalog::{ext, Info};
use loupers_core::exif_rules::Rules;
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
fn ascii(value: Option<&Value>, rules: &Rules) -> String {
    let Some(Value::Ascii(chunks)) = value else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for chunk in chunks {
        let bytes = chunk.split(|&b| b == 0).next().unwrap_or_default();
        let text = String::from_utf8_lossy(bytes);
        let part = text.trim();
        if !rules.is_empty(part) && !parts.iter().any(|s| s.eq_ignore_ascii_case(part)) {
            parts.push(part.to_owned());
        }
    }
    parts.join(" ")
}

fn number(value: Option<&Value>, idx: usize) -> Option<f64> {
    let n = match value? {
        Value::Rational(v) => v.get(idx)?.to_f64(),
        Value::SRational(v) => v.get(idx)?.to_f64(),
        v => v.get_uint(idx)? as f64,
    };
    n.is_finite().then_some(n)
}
fn positive(value: Option<&Value>, idx: usize) -> Option<f64> {
    number(value, idx).filter(|&n| n > 0.)
}
fn decimal(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
fn lens_spec(value: Option<&Value>) -> String {
    let range = |i| {
        let low = positive(value, i)?;
        let high = positive(value, i + 1)?;
        if high < low {
            return None;
        }
        Some(if low == high {
            decimal(low)
        } else {
            format!("{}–{}", decimal(low), decimal(high))
        })
    };
    let Some(focal) = range(0) else {
        return String::new();
    };
    let mut lens = format!("{focal}mm");
    if let Some(aperture) = range(2) {
        lens.push_str(&format!(" f/{aperture}"));
    }
    lens
}

pub fn inspect(p: &Path) -> Info {
    inspect_with_rules(p, Rules::builtin())
}
pub fn inspect_with_rules(p: &Path, rules: &Rules) -> Info {
    let Some(meta) = metadata(p) else {
        return Info::default();
    };
    describe(
        |tag| meta.get_field(tag, In::PRIMARY).map(|field| &field.value),
        rules,
    )
}
fn describe<'a>(field: impl Fn(Tag) -> Option<&'a Value>, rules: &Rules) -> Info {
    let text = |tag| ascii(field(tag), rules);
    let value = |tag| field(tag).and_then(|v| v.get_uint(0)).unwrap_or_default();
    let make = text(Tag::Make);
    let model = text(Tag::Model);
    let camera = rules.camera(&make, &model);
    let mut raw = text(Tag::LensModel);
    if raw.is_empty() {
        raw = lens_spec(field(Tag::LensSpecification));
    }
    let lens = rules.lens(&make, &model, &camera, &raw);
    let date = exif::DateTime::from_ascii(text(Tag::DateTimeOriginal).as_bytes())
        .map(|d| d.to_string())
        .unwrap_or_default();
    let (mut w, mut h) = (value(Tag::PixelXDimension), value(Tag::PixelYDimension));
    if w == 0 || h == 0 {
        w = value(Tag::ImageWidth);
        h = value(Tag::ImageLength);
    }
    if value(Tag::Orientation) >= 5 {
        std::mem::swap(&mut w, &mut h);
    }
    let resolution = if w > 0 && h > 0 {
        format!("{w} × {h}")
    } else {
        String::new()
    };
    let focal = positive(field(Tag::FocalLength), 0)
        .map(|n| format!("{}mm", decimal(n)))
        .unwrap_or_default();
    let aperture = positive(field(Tag::FNumber), 0)
        .map(|n| format!("f/{}", decimal(n)))
        .unwrap_or_default();
    let shutter = positive(field(Tag::ExposureTime), 0)
        .map(|n| {
            if n < 1. {
                format!("1/{} s", decimal(1. / n))
            } else {
                format!("{} s", decimal(n))
            }
        })
        .unwrap_or_default();
    let iso = match value(Tag::PhotographicSensitivity) {
        0 => String::new(),
        n => format!("ISO {n}"),
    };
    let ev = number(field(Tag::ExposureBiasValue), 0)
        .map(|n| format!("{} EV", decimal(n)))
        .unwrap_or_default();
    let exposure = [&focal, &aperture, &shutter, &iso, &ev]
        .into_iter()
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
    Info {
        camera,
        lens,
        date,
        resolution,
        focal,
        aperture,
        shutter,
        iso,
        ev,
        exposure,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ascii_padding_and_fragments() {
        let rules = Rules::builtin();
        let raw = Value::Ascii(vec![b"XF23mmF1.4 R".to_vec(), vec![], vec![]]);
        assert_eq!(ascii(Some(&raw), rules), "XF23mmF1.4 R");
        let mixed = Value::Ascii(vec![
            b"  A\0junk".to_vec(),
            b" n/a ".to_vec(),
            b"B".to_vec(),
            b"A".to_vec(),
            vec![0xff],
        ]);
        assert_eq!(ascii(Some(&mixed), rules), "A B �");
    }
    #[test]
    fn zero_exposure_and_lens_fallback() {
        let zero = Value::Rational(vec![(0, 1).into()]);
        let invalid = Value::Rational(vec![(1, 0).into()]);
        let bias = Value::SRational(vec![(0, 3).into()]);
        let iso = Value::Short(vec![0]);
        let placeholder = Value::Ascii(vec![b"----".to_vec()]);
        let spec = Value::Rational(vec![
            (24, 1).into(),
            (70, 1).into(),
            (28, 10).into(),
            (28, 10).into(),
        ]);
        let info = describe(
            |tag| match tag {
                Tag::FNumber | Tag::FocalLength | Tag::ExposureTime => Some(&zero),
                Tag::PhotographicSensitivity => Some(&iso),
                Tag::ExposureBiasValue => Some(&bias),
                Tag::LensModel => Some(&placeholder),
                Tag::LensSpecification => Some(&spec),
                _ => None,
            },
            Rules::builtin(),
        );
        assert!(
            info.focal.is_empty()
                && info.aperture.is_empty()
                && info.shutter.is_empty()
                && info.iso.is_empty()
        );
        assert_eq!(info.ev, "0 EV");
        assert_eq!(info.exposure, "0 EV");
        assert_eq!(info.lens, "24–70mm f/2.8");
        assert!(describe(|_| Some(&invalid), Rules::builtin())
            .exposure
            .is_empty());
        assert!(describe(|_| None, Rules::builtin()).exposure.is_empty());
    }
    #[test]
    #[ignore = "requires M23_SAMPLE pointing to the 23mm RAF sample"]
    fn real_raf() {
        let path = std::path::PathBuf::from(std::env::var_os("M23_SAMPLE").unwrap());
        let info = inspect(&path);
        println!("{} {info:?}", path.display());
        assert_eq!(info.lens, "XF23mmF1.4 R");
        assert_eq!(info.focal, "23mm");
    }
}
