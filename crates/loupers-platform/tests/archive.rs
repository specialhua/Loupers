use loupers_core::{archive::*, catalog::*};
use loupers_platform::exclusive;
use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
fn fail_jpg(a: &Path, b: &Path) -> io::Result<()> {
    if ext(b) == "jpg" {
        return Err(io::Error::other("Simulated failure"));
    }
    exclusive(a, b)
}
fn check(root: &Path) {
    let src = root.join("source");
    let primary = root.join("primary");
    let backup = root.join("backup");
    for d in [&primary, &backup] {
        fs::create_dir(d).unwrap()
    }
    let mut files = scan(&src).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].bundle().len(), 5);
    files[0].info.date = "2025-08-12 04:05:06".into();
    files[0].info.camera = "Fuji".into();
    let mut o = Options {
        primary: primary.display().to_string(),
        backup: backup.display().to_string(),
        join: true,
        camera: true,
        event: "Trip".into(),
        jpg: true,
        pattern: Pattern {
            prefix: "P".into(),
            date: true,
            number: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let plan = o.plan(&files[0], 0).unwrap();
    assert_eq!(plan.len(), 10);
    let stop = AtomicBool::new(false);
    let p = copy(&files, &o, &stop, exclusive, |p| {
        if p.bytes > 0 {
            stop.store(true, Ordering::Release)
        }
    })
    .unwrap();
    assert!(p.cancelled);
    stop.store(false, Ordering::Release);
    for d in [&primary, &backup] {
        assert_eq!(
            fs::read_dir(d.join("2025-08-12_Trip/Fuji"))
                .unwrap()
                .count(),
            0
        )
    }
    assert!(copy(&files, &o, &stop, fail_jpg, |_| {}).is_err());
    for (_, dst) in &plan {
        assert!(!dst.exists())
    }
    assert_eq!(
        copy(&files, &o, &stop, exclusive, |_| {}).unwrap().copied,
        1
    );
    for (a, b) in &plan {
        assert!(b.to_string_lossy().contains("2025-08-12_Trip/Fuji/"));
        assert!(b
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("P20250812_0405060001"));
        assert_eq!(
            b.to_string_lossy().contains("/JPG/"),
            a.to_string_lossy().contains(".JPG")
        );
        assert!(fs::read(a).unwrap() == fs::read(b).unwrap())
    }
    fs::write(&plan[0].1, b"existing").unwrap();
    assert_eq!(
        copy(&files, &o, &stop, exclusive, |_| {}).unwrap().skipped,
        1
    );
    assert_eq!(fs::read(&plan[0].1).unwrap(), b"existing");
    o.dedupe = true;
    assert!(o
        .plan(&files[0], 0)
        .unwrap()
        .iter()
        .all(|(_, b)| b.to_string_lossy().contains("0001_1.")));
    o.join = false;
    o.year = true;
    o.month = true;
    o.day = true;
    assert!(o.plan(&files[0], 0).unwrap()[0]
        .1
        .to_string_lossy()
        .contains("/2025/08/12_Trip/"));
    o.event = "../escape".into();
    assert!(o.plan(&files[0], 0).is_err());
    let pat = Pattern {
        original: false,
        prefix: "NEW".into(),
        number: true,
        start: 42,
        width: 3,
        ..Default::default()
    };
    let conflict = src.join("NEW042.JPG.xmp");
    fs::write(&conflict, b"keep").unwrap();
    assert!(preview(&files, &pat).unwrap()[0].conflict);
    assert!(rename(&files, &pat, exclusive).is_err());
    assert_eq!(fs::read(&conflict).unwrap(), b"keep");
    fs::remove_file(conflict).unwrap();
    assert!(rename(&files, &pat, fail_jpg).is_err());
    assert_eq!(files[0].bundle().len(), 5);
    for a in files[0].bundle() {
        assert!(a.is_file())
    }
    rename(&files, &pat, exclusive).unwrap();
    let renamed = scan(&src).unwrap();
    assert_eq!(renamed[0].bundle().len(), 5);
    for p in renamed[0].bundle() {
        assert!(p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("NEW042."))
    }
}
#[test]
fn safe_archive() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("source");
    fs::create_dir(&d).unwrap();
    for s in ["RAF", "JPG", "xmp", "RAF.xmp", "JPG.xmp"] {
        fs::write(d.join(format!("A.{s}")), s).unwrap()
    }
    check(t.path())
}
#[test]
#[ignore = "requires M1_SAMPLE pointing to a camera pair"]
fn real_archive() {
    let original = std::path::PathBuf::from(std::env::var_os("M1_SAMPLE").unwrap());
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("source");
    fs::create_dir(&d).unwrap();
    for s in ["RAF", "JPG", "RAF.xmp", "JPG.xmp"] {
        fs::copy(original.with_extension(s), d.join(format!("A.{s}"))).unwrap();
    }
    fs::copy(d.join("A.RAF.xmp"), d.join("A.xmp")).unwrap();
    check(t.path())
}

#[test]
fn collision_between_rows_and_no_replace() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for name in ["a.RAF", "b.RAF"] {
        fs::write(dir.join(name), name).unwrap()
    }
    let files = scan(dir).unwrap();
    let pattern = Pattern {
        prefix: "one".into(),
        original: false,
        ..Default::default()
    };
    assert!(preview(&files, &pattern)
        .unwrap()
        .iter()
        .all(|r| r.conflict));
    assert!(rename(&files, &pattern, exclusive).is_err());
    assert!(exclusive(&dir.join("a.RAF"), &dir.join("b.RAF")).is_err());
    for name in ["a.RAF", "b.RAF"] {
        assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), name)
    }
}
#[cfg(unix)]
#[test]
fn reject_sidecar_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let src = dir.join("A.RAF");
    fs::write(&src, "keep").unwrap();
    std::os::unix::fs::symlink(&src, dir.join("A.RAF.xmp")).unwrap();
    let files = scan(dir).unwrap();
    let pattern = Pattern {
        prefix: "new".into(),
        ..Default::default()
    };
    assert!(rename(&files, &pattern, exclusive).is_err());
    assert!(loupers_core::xmp::write(&src, &Marks::default(), &loupers_platform::Host).is_err());
    assert_eq!(fs::read_to_string(&src).unwrap(), "keep")
}
