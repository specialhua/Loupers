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
    .unwrap_err();
    assert!(matches!(p, CopyError::Cancelled(_)));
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

#[test]
fn preview_cancellable_stops_early() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..200 {
        fs::write(tmp.path().join(format!("{i:04}.RAF")), "x").unwrap();
    }
    let files = scan(tmp.path()).unwrap();
    let pat = Pattern {
        prefix: "P_".into(),
        ..Default::default()
    };
    let stop = AtomicBool::new(false);
    let mut seen = 0usize;
    let res = preview_cancellable(&files, &pat, &stop, |p| {
        seen = p.checked;
        if p.checked >= 10 {
            stop.store(true, Ordering::Release);
        }
    })
    .unwrap();
    assert!(res.is_none());
    assert!(seen >= 10 && seen < 200);
}

#[test]
fn rename_cancellable_rolls_back_reverse_and_reports_rollback_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for i in 0..5 {
        fs::write(dir.join(format!("{i:02}.RAF")), format!("raw-{i}")).unwrap();
        fs::write(dir.join(format!("{i:02}.xmp")), format!("xmp-{i}")).unwrap();
    }
    let files = scan(dir).unwrap();
    let pat = Pattern {
        prefix: "NEW_".into(),
        original: false,
        number: true,
        start: 1,
        width: 3,
        ..Default::default()
    };

    // 1. Cancel mid-rename rolls back all moved files in reverse without overwrite.
    let stop = AtomicBool::new(false);
    let out = rename_cancellable(&files, &pat, &stop, exclusive, |p| {
        if p.done >= 2 {
            stop.store(true, Ordering::Release);
        }
    });
    assert!(out.cancelled);
    assert!(out.error.is_none());
    assert!(out.rollback_errors.is_empty());
    assert_eq!(out.renamed, 0);
    for i in 0..5 {
        assert_eq!(
            fs::read_to_string(dir.join(format!("{i:02}.RAF"))).unwrap(),
            format!("raw-{i}")
        );
        assert_eq!(
            fs::read_to_string(dir.join(format!("{i:02}.xmp"))).unwrap(),
            format!("xmp-{i}")
        );
        assert!(!dir.join(format!("NEW_{:03}.RAF", i + 1)).exists());
    }

    // 2. Cancel when an external file occupies a moved source path reports rollback failure without clobbering.
    let stop2 = AtomicBool::new(false);
    let out2 = rename_cancellable(&files, &pat, &stop2, exclusive, |p| {
        if p.done == 2 && !p.rolling_back {
            fs::write(dir.join("01.RAF"), "external-keep").unwrap();
            stop2.store(true, Ordering::Release);
        }
    });
    assert!(out2.cancelled);
    assert!(out2.error.is_none());
    assert_eq!(out2.rollback_errors.len(), 1);
    assert!(out2.rollback_errors[0].contains("01.RAF"));
    assert_eq!(fs::read_to_string(dir.join("00.RAF")).unwrap(), "raw-0");
    assert_eq!(fs::read_to_string(dir.join("00.xmp")).unwrap(), "xmp-0");
    assert_eq!(fs::read_to_string(dir.join("01.xmp")).unwrap(), "xmp-1");
    assert_eq!(
        fs::read_to_string(dir.join("01.RAF")).unwrap(),
        "external-keep"
    );
    assert_eq!(
        fs::read_to_string(dir.join("NEW_002.RAF")).unwrap(),
        "raw-1"
    );
}

#[test]
fn verify_both_destinations_before_publishing_any_bundle_member() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let [src, primary, backup] = ["src", "primary", "backup"].map(|name| root.join(name));
    for dir in [&src, &primary, &backup] {
        fs::create_dir(dir).unwrap();
    }
    let raw = vec![7u8; (1 << 20) + 3];
    fs::write(src.join("A.RAF"), &raw).unwrap();
    fs::write(src.join("A.JPG"), b"jpeg").unwrap();
    fs::write(src.join("A.xmp"), b"sidecar").unwrap();
    let files = scan(&src).unwrap();
    let options = Options {
        primary: primary.display().to_string(),
        backup: backup.display().to_string(),
        verify: true,
        ..Default::default()
    };
    let stop = AtomicBool::new(false);
    let clean = || {
        for dir in [&primary, &backup] {
            assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
        }
        assert_eq!(fs::read(src.join("A.RAF")).unwrap(), raw);
    };
    for dir in [&primary, &backup] {
        let mut changed = false;
        let err = copy(&files, &options, &stop, exclusive, |p| {
            if !changed && p.bytes == raw.len() as u64 {
                let staged = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
                assert!(staged.to_string_lossy().ends_with(".loupers-copy.tmp"));
                let mut bytes = fs::read(&staged).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                fs::write(staged, bytes).unwrap();
                changed = true;
            }
        })
        .unwrap_err();
        assert!(changed);
        assert!(matches!(err,CopyError::Mismatch(path) if path == dir.join("A.RAF")));
        clean();
    }
    let err = copy(&files, &options, &stop, exclusive, |p| {
        if p.verifying && p.verified_bytes > raw.len() as u64 {
            stop.store(true, Ordering::Release);
        }
    })
    .unwrap_err();
    assert!(
        matches!(err, CopyError::Cancelled(p) if p.copied == 0 && p.verified_bytes == raw.len() as u64 + (1<<20))
    );
    clean();
    stop.store(false, Ordering::Release);
    let done = copy(&files, &options, &stop, exclusive, |_| {}).unwrap();
    assert_eq!(done.bytes, raw.len() as u64 + 11);
    assert_eq!(done.verified_bytes, 2 * done.bytes);
    assert_eq!(done.copied, 1);
    for dir in [&primary, &backup] {
        for file in files[0].bundle() {
            assert_eq!(
                fs::read(dir.join(file.file_name().unwrap())).unwrap(),
                fs::read(file).unwrap()
            );
        }
    }
}
