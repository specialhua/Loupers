use image::{codecs::jpeg::JpegEncoder, Rgb, RgbImage};
use std::{fs, io, path::Path};
fn tiff(mut tags: Vec<(u16, u16, u32, u32)>) -> Vec<u8> {
    tags.sort_unstable();
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend((tags.len() as u16).to_le_bytes());
    for (t, k, n, v) in tags {
        b.extend(t.to_le_bytes());
        b.extend(k.to_le_bytes());
        b.extend(n.to_le_bytes());
        b.extend(v.to_le_bytes())
    }
    b.extend([0; 4]);
    b
}
pub fn dng() -> Vec<u8> {
    let (w, h) = (256u32, 192u32);
    let mut b = tiff(vec![
        (254, 4, 1, 0),
        (256, 4, 1, w),
        (257, 4, 1, h),
        (258, 3, 1, 16),
        (259, 3, 1, 1),
        (262, 3, 1, 32803),
        (271, 2, 6, 320),
        (272, 2, 7, 330),
        (273, 4, 1, 512),
        (274, 3, 1, 1),
        (277, 3, 1, 1),
        (278, 4, 1, h),
        (279, 4, 1, w * h * 2),
        (284, 3, 1, 1),
        (33421, 3, 2, 0x20002),
        (33422, 1, 4, 0x02010100),
        (50706, 1, 4, 0x401),
        (50707, 1, 4, 0x101),
        (50708, 2, 13, 340),
        (50717, 4, 1, 16383),
        (50721, 10, 9, 370),
        (50778, 3, 1, 21),
    ]);
    b.resize(320, 0);
    b.extend(b"Imago\0");
    b.resize(330, 0);
    b.extend(b"Camera\0");
    b.resize(340, 0);
    b.extend(b"Imago Camera\0");
    b.resize(370, 0);
    for i in 0..9 {
        b.extend(u32::from(i % 4 == 0).to_le_bytes());
        b.extend(1u32.to_le_bytes())
    }
    b.resize(512, 0);
    for i in 0..w * h {
        b.extend((((i % w) * 48 + i / w * 12 + 512) as u16).to_le_bytes())
    }
    b
}
pub fn embedded(j: &[u8], o: u8) -> Vec<u8> {
    let mut b = tiff(vec![
        (274, 3, 1, o as u32),
        (513, 4, 1, 50),
        (514, 4, 1, j.len() as u32),
    ]);
    b.extend(j);
    b
}
pub fn jpeg(seed: u8, o: u8) -> Vec<u8> {
    let img = RgbImage::from_fn(384, 256, |x, y| {
        Rgb([
            (x * 2 / 3) as u8,
            y as u8,
            seed.wrapping_add((x / 32 * y / 32) as u8),
        ])
    });
    let mut b = vec![];
    JpegEncoder::new_with_quality(&mut b, 88)
        .encode_image(&img)
        .unwrap();
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(tiff(vec![(274, 3, 1, o as u32)]));
    let mut out = vec![255, 216, 255, 225];
    out.extend(((exif.len() + 2) as u16).to_be_bytes());
    out.extend(exif);
    out.extend(&b[2..]);
    out
}
pub fn generate(root: &Path) -> io::Result<()> {
    for dir in ["a", "b", "bad", "batch", "orient"] {
        fs::create_dir_all(root.join(dir))?
    }
    let raw = dng();
    let mut templates = vec![];
    for i in 0..32 {
        templates.push(jpeg(i * 7, 1))
    }
    for i in 0..1300 {
        let j = &templates[i % 32];
        let (ext, data) = match i % 20 {
            0 => ("dng", raw.clone()),
            1..=9 => ("tif", embedded(j, (i % 8 + 1) as u8)),
            _ => ("jpg", j.clone()),
        };
        fs::write(root.join(format!("a/{i:04}.{ext}")), data)?
    }
    for i in 0..8 {
        let j = jpeg(i * 20, i + 1);
        fs::write(root.join(format!("orient/{i}.jpg")), j)?;
        fs::write(
            root.join(format!("orient/{i}.tif")),
            embedded(&templates[0], i + 1),
        )?
    }
    for i in 0..128 {
        let (ext, data) = if i % 2 == 0 {
            ("dng", &raw)
        } else {
            ("jpg", &templates[i % 32])
        };
        fs::write(root.join(format!("batch/{i:03}.{ext}")), data)?;
        if i < 16 {
            fs::write(root.join(format!("b/{i:03}.{ext}")), data)?
        }
    }
    fs::write(root.join("bad/truncated.dng"), b"II")?;
    fs::write(root.join("bad/oob.dng"), b"II*\0\xff\xff\xff\xff")?;
    fs::write(root.join("bad/header.dng"), [0; 32])?;
    Ok(())
}
