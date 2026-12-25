#![cfg(target_os = "macos")]
use loupers_core::{catalog::*, xmp, Thumbnail};
use loupers_platform::{trash, Host};
use std::{fs, path::Path};
fn marks() -> Marks {
    Marks {
        rating: 4,
        label: "Purple".into(),
    }
}
fn run(path: &Path) {
    let pixels = Host.scaled(path, 0).unwrap();
    for m in [marks(), Marks::default(), marks()] {
        xmp::write(path, &m, &Host).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(xmp::read(path, &Host).unwrap(), m);
        assert_eq!(xmp::read_embedded(path, &Host).unwrap(), m);
    }
    let after = Host.scaled(path, 0).unwrap();
    assert_eq!((pixels.width, pixels.height), (after.width, after.height));
    assert!(pixels.rgba8 == after.rgba8, "pixels changed for {path:?}");
}
#[test]
fn native_images() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("test.bmp");
    // Bottom-up RGB checkerboard, padded to four bytes.
    let mut bmp = vec![0u8; 54 + 64 * 64 * 3];
    bmp[..2].copy_from_slice(b"BM");
    for (i, n) in [
        (2, 12342u32),
        (10, 54),
        (14, 40),
        (18, 64),
        (22, 64),
        (26, 0x180001),
    ] {
        bmp[i..i + 4].copy_from_slice(&n.to_le_bytes())
    }
    for (i, v) in bmp[54..].iter_mut().enumerate() {
        *v = (i * 71) as u8
    }
    fs::write(&source, bmp).unwrap();
    for format in ["jpeg", "png", "tiff", "heic"] {
        let dst = root.path().join(format!("img.{format}"));
        let result = std::process::Command::new("sips")
            .args(["-s", "format", format])
            .arg(&source)
            .arg("--out")
            .arg(&dst)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        attribute_fixture(&dst);
        run(&dst);
        verify_attributes(&dst);
        let alias = dst.with_extension(format!("{format}.link"));
        fs::hard_link(&dst, &alias).unwrap();
        let before = fs::read(&dst).unwrap();
        assert!(xmp::write(&dst, &Marks::default(), &Host).is_err());
        assert_eq!(before, fs::read(&dst).unwrap());
    }
}
#[test]
fn temporary_pair_trash() {
    let d = tempfile::tempdir().unwrap();
    for f in ["A.RAF", "A.JPG", "A.RAF.xmp", "A.JPG.xmp", "A.xmp"] {
        fs::write(d.path().join(f), f).unwrap()
    }
    let photos = scan(d.path()).unwrap();
    let paths = photos[0].bundle();
    assert_eq!(paths.len(), 5);
    let mut b = trash(paths.clone()).unwrap();
    assert!(paths.iter().all(|p| !p.exists()));
    fs::write(&paths[0], b"other photo").unwrap();
    assert!(b.restore().is_err());
    assert_eq!(fs::read(&paths[0]).unwrap(), b"other photo");
    fs::remove_file(&paths[0]).unwrap();
    b.restore().unwrap();
    for p in paths {
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            p.file_name().unwrap().to_str().unwrap()
        )
    }
}
#[test]
fn dual_sidecars() {
    let root = tempfile::tempdir().unwrap();
    let raw = root.path().join("A.RAF");
    fs::write(&raw, b"raw").unwrap();
    let [stem, name] = sidecars(&raw);
    let dark = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:version="5"><darktable:mask>xx</darktable:mask></rdf:Description></rdf:RDF>"#;
    fs::write(&name, dark).unwrap();
    xmp::write(&raw, &marks(), &Host).unwrap();
    let updated = fs::read_to_string(&name).unwrap();
    assert!(updated.contains("<darktable:mask>xx</darktable:mask>"));
    assert!(stem.exists());
    assert_eq!(xmp::read(&raw, &Host).unwrap(), marks());
    fs::write(&stem, dark).unwrap();
    xmp::write(&raw, &Marks::default(), &Host).unwrap();
    assert_eq!(xmp::read(&raw, &Host).unwrap(), Marks::default());
    assert!(fs::read_to_string(&name).unwrap().contains("Rating=\"0\""));
    for i in 0..5 {
        xmp::write(
            &raw,
            &Marks {
                rating: -1,
                label: BRIDGE[i].into(),
            },
            &Host,
        )
        .unwrap();
        assert_eq!(
            xmp::read(&raw, &Host).unwrap(),
            Marks {
                rating: -1,
                label: LABELS[i].into()
            }
        );
        for path in [&name, &stem] {
            let s = fs::read_to_string(path).unwrap();
            assert!(
                s.contains(BRIDGE[i]) && s.contains("MetadataDate") && s.contains("darktable:mask")
            );
        }
    }
    assert_eq!(fs::read(&raw).unwrap(), b"raw");
    fs::write(&stem, "broken").unwrap();
    assert!(xmp::write(&raw, &marks(), &Host).is_err());
    assert_eq!(fs::read_to_string(&stem).unwrap(), "broken")
}
#[test]
#[ignore = "requires a local RAF/JPG pair with darktable sidecar"]
fn copied_camera_pair() {
    let original = std::path::PathBuf::from(std::env::var_os("M1_SAMPLE").unwrap());
    let d = tempfile::tempdir().unwrap();
    let raw = d.path().join("copy.RAF");
    let jpg = d.path().join("copy.JPG");
    let x = sidecars(&raw)[1].clone();
    for (a, b) in [
        (original.clone(), &raw),
        (original.with_extension("JPG"), &jpg),
        (sidecars(&original)[1].clone(), &x),
    ] {
        fs::copy(a, b).unwrap();
    }
    let before = fs::read_to_string(&x).unwrap();
    assert!(before.contains("darktable:"));
    xmp::write(&raw, &marks(), &Host).unwrap();
    assert_eq!(xmp::read(&raw, &Host).unwrap(), marks());
    assert_eq!(
        fs::read_to_string(&x)
            .unwrap()
            .matches("darktable:")
            .count(),
        before.matches("darktable:").count()
    );
    assert!(fs::read(&original).unwrap() == fs::read(&raw).unwrap());
    let jside = sidecars(&jpg)[1].clone();
    fs::copy(&sidecars(&original.with_extension("JPG"))[1], &jside).unwrap();
    let xml = fs::read_to_string(&jside).unwrap();
    run(&jpg);
    assert_eq!(
        fs::read_to_string(&jside)
            .unwrap()
            .matches("darktable:")
            .count(),
        xml.matches("darktable:").count()
    );
}

#[test]
fn hdr_gain_map_and_profile() {
    use std::process::Command;
    let tmp = tempfile::tempdir().unwrap();
    let tool = tmp.path().join("gain");
    let img = tmp.path().join("gain.heic");
    assert!(Command::new("clang")
        .args([
            "-fobjc-arc",
            "tests/gain.m",
            "-framework",
            "CoreImage",
            "-framework",
            "Foundation",
            "-framework",
            "ImageIO",
            "-framework",
            "CoreGraphics",
            "-o"
        ])
        .arg(&tool)
        .status()
        .unwrap()
        .success());
    let before = Command::new(&tool).arg(&img).arg("make").output().unwrap();
    if before.status.code() == Some(77) {
        return;
    }
    assert!(
        before.status.success(),
        "{:?}: {}",
        before.status,
        String::from_utf8_lossy(&before.stderr)
    );
    run(&img);
    let after = Command::new(&tool).arg(&img).output().unwrap();
    assert!(after.status.success() && before.stdout == after.stdout);
}

fn attribute_fixture(path: &Path) {
    for (tool, args) in [
        ("xattr", vec!["-w", "org.loupers.test", "unchanged"]),
        ("chmod", vec!["+a", "everyone allow read"]),
    ] {
        assert!(std::process::Command::new(tool)
            .args(args)
            .arg(path)
            .status()
            .unwrap()
            .success());
    }
}
fn verify_attributes(path: &Path) {
    let read = |tool: &str, args: &[&str]| {
        String::from_utf8(
            std::process::Command::new(tool)
                .args(args)
                .arg(path)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
    };
    assert_eq!(
        read("xattr", &["-p", "org.loupers.test"]).trim(),
        "unchanged"
    );
    assert!(read("ls", &["-le"]).contains("everyone allow read"));
}

#[test]
fn both_sidecars_keep_attributes_and_refuse_hard_links() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("a.dng");
    fs::write(&raw, b"sensor").unwrap();
    let [primary, secondary] = sidecars(&raw);
    xmp::write(&raw, &Marks::default(), &Host).unwrap();
    fs::copy(&primary, &secondary).unwrap();
    for p in [&primary, &secondary] {
        attribute_fixture(p);
    }
    xmp::write(&raw, &marks(), &Host).unwrap();
    for p in [&primary, &secondary] {
        verify_attributes(p);
        let link = dir.path().join("alias");
        fs::hard_link(p, &link).unwrap();
        let before = [&primary, &secondary].map(|p| fs::read(p).unwrap());
        assert!(xmp::write(&raw, &Marks::default(), &Host).is_err());
        assert_eq!(before, [&primary, &secondary].map(|p| fs::read(p).unwrap()));
        fs::remove_file(link).unwrap();
    }
    assert_eq!(fs::read(raw).unwrap(), b"sensor");
}
