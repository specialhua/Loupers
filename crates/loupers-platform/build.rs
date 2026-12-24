fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/mac.m");
        cc::Build::new()
            .file("src/mac.m")
            .flag("-fobjc-arc")
            .compile("loupers_host");
        for f in [
            "AppKit",
            "DiskArbitration",
            "ImageIO",
            "CoreGraphics",
            "Foundation",
        ] {
            println!("cargo:rustc-link-lib=framework={f}")
        }
    }
}
