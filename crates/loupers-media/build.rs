fn main() {
    println!("cargo:rerun-if-changed=vendor");
    let mut build = cc::Build::new();
    println!("cargo:rerun-if-changed=params.cpp");
    build.file("params.cpp");
    build
        .cpp(true)
        .std("c++17")
        .include("vendor")
        .warnings(false)
        .define("LIBRAW_NODLL", None);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build.define("_USE_MATH_DEFINES", None);
    }
    let sources = include_str!("vendor/Makefile.am")
        .split_once("lib_libraw_a_SOURCES = ")
        .unwrap()
        .1
        .split("lib_libraw_r_a_CXXFLAGS")
        .next()
        .unwrap();
    for file in sources.replace('\\', " ").split_whitespace() {
        build.file(format!("vendor/{file}"));
    }
    build.compile("raw_r");
}
