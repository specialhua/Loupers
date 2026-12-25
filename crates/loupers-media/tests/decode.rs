use loupers_core::*;
use loupers_media::{fixtures::*, Decoder, Pool};
use std::{fs, path::PathBuf};
fn dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("loupers-{}-{name}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
}
#[test]
fn real_raw_pool() {
    let root = dir("pool");
    let p = root.join("a.dng");
    fs::write(&p, dng()).unwrap();
    assert!(Decoder.extract_embedded_jpeg(&p).unwrap().is_none());
    let pool = Pool::new(4, || {});
    for id in 0..40 {
        pool.queue.submit(Job {
            companion: None,
            raw_preview: Default::default(),
            confirmed_bytes: None,
            priority: Priority::Visible,
            generation: 0,
            id,
            path: if id % 5 == 0 {
                root.join("missing")
            } else {
                p.clone()
            },
            tier: DecodeTier::FullRes,
        });
    }
    for _ in 0..40 {
        let (j, result) = pool
            .rx
            .recv_timeout(std::time::Duration::from_secs(15))
            .unwrap();
        if j.id % 5 == 0 {
            assert!(result.is_err())
        } else {
            let b = result.unwrap().image;
            assert_eq!((b.width, b.height, b.rgba8.len()), (128, 96, 128 * 96 * 4));
            assert!(b.rgba8.chunks_exact(4).any(|v| v[0] > 20));
        }
    }
    let counts = pool.queue.counts();
    assert_eq!(counts.full_peak, 1);
    assert_eq!(counts.full_started, 40);
    let explicit = Pool::with_platform(2, || {}, None, true);
    explicit.queue.submit(Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        priority: Priority::Preview,
        generation: 0,
        id: 1,
        path: p.clone(),
        tier: DecodeTier::FullRes,
    });
    let img = explicit.rx.recv().unwrap().1.unwrap().image;
    assert_eq!((img.width, img.height), (256, 192));
    fs::remove_dir_all(root).unwrap()
}
#[test]
fn orientation_and_corruption() {
    let root = dir("orient");
    let t = root.join("test.tif");
    let j = root.join("test.jpg");
    let plain = jpeg(0, 1);
    for o in 1..=8 {
        fs::write(&t, embedded(&plain, o)).unwrap();
        fs::write(&j, jpeg(0, o)).unwrap();
        assert_eq!(Decoder.extract_embedded_jpeg(&t).unwrap().unwrap(), plain);
        let a = Decoder.decode_thumbnail(&t, 512).unwrap();
        let b = Decoder.decode_thumbnail(&j, 512).unwrap();
        assert_eq!(a.rgba8, b.rgba8);
        assert_eq!(a.width, if o >= 5 { 256 } else { 384 });
        let expected = [
            (0, 0),
            (255, 0),
            (255, 255),
            (0, 255),
            (0, 0),
            (0, 255),
            (255, 255),
            (255, 0),
        ][o as usize - 1];
        assert!(a.rgba8[0].abs_diff(expected.0) < 10 && a.rgba8[1].abs_diff(expected.1) < 10);
    }
    for b in [
        b"II".as_slice(),
        b"II*\0\xff\xff\xff\xff",
        b"corrupted",
        b"\0\0\0\x01ftyp",
    ] {
        fs::write(&t, b).unwrap();
        assert!(Decoder.extract_embedded_jpeg(&t).ok().flatten().is_none())
    }
    fs::remove_dir_all(root).unwrap()
}

#[test]
fn nested_canon_and_fuji_preview_ranges() {
    fn atom(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        b.extend(tag);
        b.extend(body);
        b
    }
    let root = dir("containers");
    let path = root.join("camera.raw");
    let j = jpeg(12, 6);
    let mut body = vec![0; 16];
    body.extend(&j);
    let mut uuid = vec![0; 24];
    uuid.extend(atom(b"PRVW", &body));
    let mut cr3 = atom(b"ftyp", b"crx ");
    cr3.extend(atom(b"uuid", &uuid));
    let mut raf = vec![0; 100];
    raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
    raf[84..88].copy_from_slice(&100u32.to_be_bytes());
    raf[88..92].copy_from_slice(&(j.len() as u32).to_be_bytes());
    raf.extend(&j);
    for mut data in [cr3, raf] {
        fs::write(&path, &data).unwrap();
        assert_eq!(Decoder.extract_embedded_jpeg(&path).unwrap().unwrap(), j);
        let img = Decoder.decode_thumbnail(&path, 96).unwrap();
        assert_eq!((img.width, img.height), (64, 96));
        data.pop();
        fs::write(&path, &data).unwrap();
        assert!(Decoder
            .extract_embedded_jpeg(&path)
            .ok()
            .flatten()
            .is_none());
    }
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn invalid_preview_falls_back_to_raw() {
    let mut b = dng();
    let n = u16::from_le_bytes([b[8], b[9]]) as usize;
    let pos = 10 + n * 12;
    b[pos..pos + 4].copy_from_slice(&450u32.to_le_bytes());
    let mut preview = embedded(&[255, 216, 255, 0, 1, 2], 1);
    preview[30..34].copy_from_slice(&492u32.to_le_bytes());
    b[450..450 + preview.len() - 8].copy_from_slice(&preview[8..]);
    let root = dir("fallback");
    let path = root.join("preview.dng");
    fs::write(&path, b).unwrap();
    assert!(Decoder.extract_embedded_jpeg(&path).unwrap().is_some());
    let img = Decoder.decode_thumbnail(&path, 128).unwrap();
    assert_eq!((img.width, img.height), (128, 96));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn png_and_tiff_fallback_check_working_size_before_decode() {
    let dir = tempfile::tempdir().unwrap();
    let image = image::GrayImage::new(4096, 2049);
    for format in ["png", "tiff"] {
        let file = dir.path().join(format!("large.{format}"));
        image.save(&file).unwrap();
        let error = Decoder.decode_thumbnail(&file, 256).unwrap_err();
        assert!(error.contains("budget"), "{error}");
    }
}
