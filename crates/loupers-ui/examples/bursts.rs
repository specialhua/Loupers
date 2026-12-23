use std::time::Instant;
fn main() {
    let files =
        loupers_core::catalog::scan(std::path::Path::new(&std::env::args_os().nth(1).unwrap()))
            .unwrap();
    let t = Instant::now();
    let graph = loupers_media::similar::detect(
        &files,
        &loupers_platform::Host,
        &Default::default(),
        |_| {},
    )
    .unwrap();
    println!(
        "photos={} edges={} errors={} scan_ms={} peak_bytes={}",
        files.len(),
        graph.edges(),
        graph.errors,
        t.elapsed().as_millis(),
        loupers_platform::usage().1
    );
    for pct in [50, 65, 75, 90] {
        let t = Instant::now();
        let g = graph.groups(pct);
        println!(
            "{}% groups={} members={} largest={} us={}",
            pct,
            g.len(),
            g.iter().map(Vec::len).sum::<usize>(),
            g.iter().map(Vec::len).max().unwrap_or(0),
            t.elapsed().as_micros()
        );
    }
    assert_eq!(graph.errors, 0);
}
