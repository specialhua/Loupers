use loupers_core::*;
use loupers_media::Pool;
fn main() {
    let root = std::env::args_os().nth(1).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    paths.sort();
    for workers in [1, 4, 4, 1, 1, 4] {
        let pool = Pool::new(workers, || {});
        let start = std::time::Instant::now();
        let count = paths.len() * 4;
        for (id, p) in paths.iter().cycle().take(count).enumerate() {
            pool.queue.submit(Job {
                companion: None,
                raw_preview: Default::default(),
                confirmed_bytes: None,
                generation: 0,
                id: id as u64,
                path: p.clone(),
                tier: DecodeTier::FullRes,
                priority: Priority::Visible,
            })
        }
        for _ in 0..count {
            std::hint::black_box(pool.rx.recv().unwrap().1.unwrap());
        }
        println!(
            "{workers},{count},{:.2}",
            count as f64 / start.elapsed().as_secs_f64()
        );
    }
}
