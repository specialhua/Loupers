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
        priority: Priority::Preview,
        generation: 0,
        id: 1,
        path: path.clone(),
        tier: DecodeTier::FullRes,
    });
    let img = pool.rx.recv().unwrap().1.unwrap();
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
