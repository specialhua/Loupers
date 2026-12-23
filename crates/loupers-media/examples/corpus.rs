fn main() {
    let dir = std::env::args_os().nth(1).unwrap();
    loupers_media::fixtures::generate(std::path::Path::new(&dir)).unwrap();
}
