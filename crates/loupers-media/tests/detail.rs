use loupers_core::*;
use loupers_media::{fixtures, Decoder, Pool};
use std::{fs, io::Cursor, sync::atomic::Ordering};

fn preview() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(1920, 288, image::Rgb([54, 120, 232]))
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn larger_dimensions_win_even_if_compressed_smaller() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("burst.CR3");
    fn atom(name: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        out.extend(name);
        out.extend(body);
        out
    }
    let mut large = vec![0; 16];
    let full = preview();
    large.extend(&full);
    let mut tiny = vec![0; 16];
    tiny.extend(fixtures::jpeg(1, 1));
    tiny.resize(large.len() + 16384, 0);
    let mut cr3 = atom(b"ftyp", b"crx ");
    cr3.extend(atom(b"THMB", &tiny));
    cr3.extend(atom(b"PRVW", &large));
    fs::write(&path, cr3).unwrap();
    assert!(Decoder.extract_embedded_jpeg(&path).unwrap().unwrap() == full);
    let img = Decoder.decode_full_res(&path).unwrap();
    assert_eq!((img.width, img.height), (1920, 288));
    assert_eq!(img.rgba8[3], 255);
    assert!(img.rgba8[2] > 220)
}

#[test]
fn raw_rotation_and_companion_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.dng");
    fs::write(&path, fixtures::embedded(&preview(), 6)).unwrap();
    let pool = Pool::new(4, || {});
    pool.queue.submit(Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        priority: Priority::Preview,
        generation: 0,
        id: 1,
        path: path.clone(),
        tier: DecodeTier::FullRes,
    });
    let img = pool.rx.recv().unwrap().1.unwrap().image;
    assert_eq!((img.width, img.height), (288, 1920));
    assert_eq!(pool.embedded_full.load(Ordering::Relaxed), 1);
    fs::write(&path, fixtures::embedded(&fixtures::jpeg(0, 1), 1)).unwrap();
    fs::write(path.with_extension("JPG"), preview()).unwrap();
    let img = Decoder.decode_full_res(&path).unwrap();
    assert_eq!((img.width, img.height), (1920, 288));
}

#[test]
fn cancel_superseded_detail_while_worker_is_busy() {
    let queue = Scheduler::default();
    let job = |id, tier| Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        id,
        tier,
        generation: 0,
        priority: Priority::Preview,
        path: "sample".into(),
    };
    queue.submit(job(1, DecodeTier::FullRes));
    let active = queue.next().unwrap();
    assert!(queue.begin(&active));
    queue.submit(job(2, DecodeTier::FullRes));
    queue.submit(job(3, DecodeTier::FullRes));
    queue.submit(job(4, DecodeTier::Thumb256));
    let thumb = queue.next().unwrap();
    assert_eq!(thumb.id, 4);
    assert!(queue.begin(&thumb));
    assert!(queue.finish(&thumb));
    let dropped = queue.prune(|id, _| (id == 3).then_some(Priority::Preview));
    assert_eq!(dropped, [(2, DecodeTier::FullRes)]);
    assert_eq!(queue.prune(|_, _| None), [(3, DecodeTier::FullRes)]);
    assert!(queue.finish(&active));
    let c = queue.counts();
    assert_eq!(
        (
            c.full_peak,
            c.full_started,
            c.full_active,
            c.cancelled_before_decode
        ),
        (1, 1, 0, 2)
    );
}

#[test]
fn full_demosaic_bypasses_embedded_preview_and_tracks_path() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sensor.dng");
    // Use real sensor DNG fixture; full_demosaic must use libraw_full_demosaic, not half or embedded.
    fs::write(&path, fixtures::dng()).unwrap();
    let pool = Pool::with_platform(2, || {}, None, true);
    pool.queue.submit(Job {
        companion: None,
        raw_preview: Default::default(),
        confirmed_bytes: None,
        priority: Priority::Preview,
        generation: 0,
        id: 1,
        path: path.clone(),
        tier: DecodeTier::FullRes,
    });
    let full = pool.rx.recv().unwrap().1.unwrap().image;
    assert_eq!(
        pool.detail_stats
            .libraw_full_demosaic
            .load(Ordering::Relaxed),
        1
    );
    assert_eq!(pool.detail_stats.embedded_full.load(Ordering::Relaxed), 0);
    assert_eq!(
        pool.detail_stats.libraw_half_full.load(Ordering::Relaxed),
        0
    );
    assert_eq!(
        full.rgba8.len(),
        (full.width as usize) * (full.height as usize) * 4
    );
    assert!(full.rgba8.chunks_exact(4).all(|px| px[3] == 255));

    // Compare against default half-size sensor fallback to confirm full_demosaic is genuinely larger.
    let half = Decoder.decode_full_res(&path).unwrap();
    assert!(
        full.width >= half.width && full.height >= half.height,
        "full {:?} should not be smaller than half {:?}",
        (full.width, full.height),
        (half.width, half.height)
    );
}

#[test]
#[ignore = "requires M33_SAMPLE pointing to a local 40MP+ RAW file (read-only)"]
fn measure_single_full_demosaic_rss() {
    let sample = std::path::PathBuf::from(std::env::var_os("M33_SAMPLE").expect("M33_SAMPLE"));
    let t0 = std::time::Instant::now();
    let img = loupers_media::decode_full_demosaic(&sample).unwrap();
    let ms = t0.elapsed().as_millis();
    assert!(img.width > 0 && img.height > 0);
    assert_eq!(
        img.rgba8.len(),
        (img.width as usize) * (img.height as usize) * 4
    );
    eprintln!(
        "M33 single full_demosaic: {}x{} ({:.2} MP) in {} ms, rgba={} bytes",
        img.width,
        img.height,
        (img.width as f64 * img.height as f64) / 1e6,
        ms,
        img.rgba8.len()
    );
}

#[test]
fn preview_and_detail_follow_matched_jpeg_without_changing_raw_target() {
    use loupers_media::Source;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pair.DNG");
    let pair = dir.path().join("PAIR.JpG");
    let pool = Pool::new(1, || {});
    let decode = |tier, confirmed_bytes| {
        pool.queue.submit(Job {
            generation: 0,
            id: 1,
            priority: Priority::Preview,
            path: path.clone(),
            companion: Some(pair.clone()),
            tier,
            raw_preview: Default::default(),
            confirmed_bytes,
        });
        let (job, result) = pool.rx.recv().unwrap();
        assert_eq!(job.path, path);
        result
    };
    let raw = fixtures::dng();
    fs::write(&path, &raw).unwrap();
    let estimate = loupers_media::full_estimate(&path).unwrap();
    assert_eq!(estimate.bytes, 256 * 192 * 14);
    let embedded = fixtures::embedded(&preview(), 6);
    let mut rotated = fixtures::jpeg(0, 6);
    let end = 4 + u16::from_be_bytes([rotated[4], rotated[5]]) as usize;
    rotated.truncate(end);
    rotated.extend_from_slice(&preview()[2..]);
    fs::write(&pair, rotated).unwrap();
    for tier in [DecodeTier::PreviewScreen, DecodeTier::FullRes] {
        let frame = decode(tier, None).unwrap();
        assert_eq!(frame.source, Source::Companion);
        assert!(frame.image.height > frame.image.width);
    }
    assert_eq!(
        decode(DecodeTier::FullRes, Some(estimate.bytes))
            .unwrap()
            .source,
        Source::Sensor
    );
    assert!(decode(DecodeTier::FullRes, Some(estimate.bytes - 1)).is_err());
    assert_eq!(fs::read(&path).unwrap(), raw);
    for bytes in [vec![255, 216, 255, 0], fixtures::jpeg(0, 1)] {
        fs::write(&pair, bytes).unwrap();
        assert_eq!(
            decode(DecodeTier::FullRes, None).unwrap().source,
            Source::Half
        );
    }
    fs::write(&path, embedded).unwrap();
    fs::write(&pair, preview()).unwrap();
    for tier in [DecodeTier::PreviewScreen, DecodeTier::FullRes] {
        let frame = decode(tier, None).unwrap();
        assert_eq!(frame.source, Source::Embedded);
        assert!(frame.image.height > frame.image.width);
    }
    assert!(decode(DecodeTier::FullRes, Some(u64::MAX)).is_err());
    fs::remove_file(pair.clone()).unwrap();
    fs::write(&path, fixtures::embedded(&fixtures::jpeg(1, 1), 1)).unwrap();
    let retained = decode(DecodeTier::PreviewScreen, None).unwrap();
    assert_eq!(retained.source, Source::Embedded);
    assert!(retained.warning.is_some());
}

#[test]
fn explicit_preview_sources_keep_identity_orientation_and_budgets() {
    use loupers_media::Source;
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("A.dng");
    let jpg = dir.path().join("a.JpG");
    let embedded = fixtures::embedded(&preview(), 6);
    fs::write(&raw, &embedded).unwrap();
    fs::write(&jpg, fixtures::jpeg(5, 1)).unwrap();
    let pool = Pool::new(1, || {});
    let decode = |tier, raw_preview| {
        pool.queue.submit(Job {
            id: 7,
            generation: 0,
            priority: Priority::Preview,
            path: raw.clone(),
            companion: Some(jpg.clone()),
            confirmed_bytes: None,
            tier,
            raw_preview,
        });
        let (job, frame) = pool.rx.recv().unwrap();
        assert_eq!(job.path, raw);
        frame.unwrap()
    };
    for tier in [DecodeTier::PreviewScreen, DecodeTier::FullRes] {
        for choice in [RawPreview::Auto, RawPreview::Embedded] {
            let f = decode(tier, choice);
            assert_eq!(f.source, Source::Embedded);
            assert!(f.image.height > f.image.width);
            assert!(f.image.rgba8[2] > 220);
        }
        let f = decode(tier, RawPreview::Companion);
        assert_eq!(f.source, Source::Companion);
        assert_eq!((f.image.width, f.image.height), (384, 256));
        assert!(f.image.rgba8[2] < 20);
        // A TIFF containing just an embedded JPEG has no decodable sensor plane.
        assert_eq!(decode(tier, RawPreview::Half).source, Source::Embedded);
    }
    assert_eq!(fs::read(&raw).unwrap(), embedded);
    // Even an explicitly selected JPEG must respect the encoded detail cap.
    fs::OpenOptions::new()
        .write(true)
        .open(&jpg)
        .unwrap()
        .set_len((32 << 20) + 1)
        .unwrap();
    assert_eq!(
        decode(DecodeTier::FullRes, RawPreview::Companion).source,
        Source::Embedded
    );
    fs::write(&jpg, b"broken").unwrap();
    assert_eq!(
        decode(DecodeTier::PreviewScreen, RawPreview::Companion).source,
        Source::Embedded
    );
    fs::remove_file(&jpg).unwrap();
    assert_eq!(
        decode(DecodeTier::FullRes, RawPreview::Companion).source,
        Source::Embedded
    );
    fs::write(&jpg, preview()).unwrap();
    fs::write(&raw, fixtures::embedded(&fixtures::jpeg(5, 1), 1)).unwrap();
    assert_eq!(
        decode(DecodeTier::FullRes, RawPreview::Embedded).source,
        Source::Embedded
    );
    assert_eq!(
        decode(DecodeTier::FullRes, RawPreview::Auto).source,
        Source::Companion
    );
    fs::write(&raw, fixtures::dng()).unwrap();
    for tier in [DecodeTier::PreviewScreen, DecodeTier::FullRes] {
        let f = decode(tier, RawPreview::Half);
        assert_eq!(f.source, Source::Half);
        assert_eq!((f.image.width, f.image.height), (128, 96));
    }
    assert_eq!(
        pool.detail_stats
            .libraw_full_demosaic
            .load(Ordering::Relaxed),
        0
    );
}
