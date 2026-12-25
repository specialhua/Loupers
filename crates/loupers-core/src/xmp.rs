use crate::catalog::*;
use roxmltree::Document;
use std::{
    fs,
    io::{self, Read, Write},
    ops::Range,
    path::Path,
};
type Result<T> = std::result::Result<T, String>;
const NS: &str = "http://ns.adobe.com/xap/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const EMPTY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#;
const JPEG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const PNG: &[u8] = b"XML:com.adobe.xmp\0\0\0\0\0";
fn err(e: impl ToString) -> String {
    e.to_string()
}
pub trait Embedded {
    fn preserve_attributes(&self, source: &Path, staged: &Path) -> Result<()>;
    fn read_native(&self, p: &Path) -> Result<Marks>;
    fn copy_native(&self, p: &Path, tmp: &Path, m: &Marks, date: &str) -> Result<()>;
}
pub fn editable(path: &Path) -> Result<()> {
    if path.is_symlink() {
        return Err("Will not replace symbolic link".into());
    }
    let _parent = path.parent().ok_or("Missing parent")?;
    Ok(())
}
fn parse(s: &str) -> Result<Marks> {
    let doc = Document::parse(s).map_err(err)?;
    let field = |k: &str| {
        doc.descendants()
            .filter(|n| n.has_tag_name((RDF, "Description")))
            .find_map(|n| {
                n.attribute((NS, k)).or_else(|| {
                    n.children()
                        .find(|e| e.has_tag_name((NS, k)))
                        .and_then(|e| e.text())
                })
            })
            .unwrap_or("")
            .to_owned()
    };
    Ok(Marks {
        rating: field("Rating").trim().parse().unwrap_or(0),
        label: field("Label"),
    })
}
fn patch(xml: &str, m: &Marks, date: &str) -> Result<String> {
    let doc = Document::parse(xml).map_err(err)?;
    let desc = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name((RDF, "Description"))
                && n.parent().is_some_and(|p| p.has_tag_name((RDF, "RDF")))
        })
        .collect::<Vec<_>>();
    let first = desc.first().ok_or("Missing rdf:Description")?;
    let mut edits = vec![];
    let mut add = String::new();
    let prefix = first.lookup_prefix(NS).unwrap_or("xmp");
    if first
        .lookup_namespace_uri(Some(prefix))
        .is_some_and(|ns| ns != NS)
    {
        return Err("XMP namespace conflict".into());
    }
    if first.lookup_prefix(NS).is_none() {
        add = format!(" xmlns:xmp=\"{NS}\"")
    }
    for (key, val) in [
        ("Rating", m.rating.to_string()),
        ("Label", m.label.clone()),
        ("MetadataDate", date.to_string()),
    ] {
        let value = val
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
            .replace('>', "&gt;");
        let mut found = false;
        for n in &desc {
            if let Some(a) = n.attribute_node((NS, key)) {
                edits.push((a.range_value(), value.clone()));
                found = true
            }
            for c in n.children().filter(|e| e.has_tag_name((NS, key))) {
                if c.children().any(|e| !e.is_text()) {
                    return Err("Cannot replace structured XMP value".into());
                }
                let r = c.range();
                let src = &xml[r.clone()];
                if src.ends_with("/>") {
                    let name = src[1..].split([' ', '/', '\n', '\t']).next().unwrap();
                    edits.push((r.end - 2..r.end, format!(">{value}</{name}>")))
                } else {
                    let a = r.start + src.find('>').ok_or("Bad tag")? + 1;
                    let b = r.start + src.rfind('<').ok_or("Bad tag")?;
                    edits.push((a..b, value.clone()))
                }
                found = true;
            }
        }
        if !found {
            add.push_str(&format!(" {prefix}:{key}=\"{value}\""))
        }
    }
    let start = first.range().start;
    let i = start
        + xml[start..]
            .find(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')
            .ok_or("Bad description")?;
    edits.push((i..i, add));
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = xml.to_string();
    for (r, s) in edits.into_iter().rev() {
        out.replace_range(r, &s)
    }
    if &parse(&out)? != m {
        return Err("XMP verification failed".into());
    }
    Ok(out)
}
// Locate a single standard XMP segment without traversing compressed JPEG pixels.
fn packet(b: &[u8], png: bool) -> Result<(Range<usize>, Option<&str>)> {
    let mut pos = if png { 8 } else { 2 };
    if !(if png {
        b.starts_with(b"\x89PNG\r\n\x1a\n")
    } else {
        b.starts_with(&[255, 216])
    }) {
        return Err("Bad image signature".into());
    }
    let mut found = None;
    let mut insert = pos;
    loop {
        let h = b.get(pos..pos + 8).ok_or("Truncated image")?;
        let (end, data, prefix) = if png {
            let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as usize;
            if &h[4..] == b"IEND" {
                break;
            }
            let next = pos
                .checked_add(n + 12)
                .filter(|&v| v <= b.len())
                .ok_or("Invalid PNG chunk")?;
            if &h[4..] == b"IHDR" {
                insert = next
            }
            if &h[4..] != b"iTXt" {
                pos = next;
                continue;
            }
            let d = &b[pos + 8..next - 4];
            if d.starts_with(b"XML:com.adobe.xmp\0") && !d.starts_with(PNG) {
                return Err("Unsupported compressed or localized XMP".into());
            }
            (next, d, PNG)
        } else {
            if h[0] != 255 {
                return Err("Bad JPEG marker".into());
            }
            if matches!(h[1], 218 | 217) {
                break;
            }
            if h[1] == 255 {
                pos += 1;
                continue;
            }
            let n = u16::from_be_bytes([h[2], h[3]]) as usize;
            if n < 2 || pos + n + 2 > b.len() {
                return Err("Invalid JPEG segment".into());
            }
            let next = pos + 2 + n;
            if h[1] == 224 || h[1] == 225 {
                insert = next
            }
            if h[1] != 225 {
                pos = next;
                continue;
            }
            (next, &b[pos + 4..next], JPEG)
        };
        if let Some(payload) = data.strip_prefix(prefix) {
            if found.is_some() {
                return Err("Ambiguous XMP packets".into());
            }
            found = Some((
                pos..end,
                Some(
                    std::str::from_utf8(payload)
                        .map_err(err)?
                        .trim_end_matches('\0'),
                ),
            ))
        }
        pos = end;
    }
    Ok(found.unwrap_or((insert..insert, None)))
}
fn update_image(mut b: Vec<u8>, png: bool, m: &Marks, date: &str) -> Result<Vec<u8>> {
    let (r, old) = packet(&b, png)?;
    let xml = patch(old.unwrap_or(EMPTY), m, date)?;
    let mut part = vec![];
    if png {
        part.extend(((PNG.len() + xml.len()) as u32).to_be_bytes());
        part.extend(b"iTXt");
        part.extend(PNG);
        part.extend(xml.as_bytes());
        part.extend(crc32fast::hash(&part[4..]).to_be_bytes())
    } else {
        let n = u16::try_from(2 + JPEG.len() + xml.len()).map_err(|_| "XMP exceeds APP1")?;
        part.extend([255, 225]);
        part.extend(n.to_be_bytes());
        part.extend(JPEG);
        part.extend(xml.as_bytes())
    }
    b.splice(r, part);
    Ok(b)
}
pub fn read(p: &Path, host: &dyn Embedded) -> Result<Marks> {
    let mut m = read_packet(p, host)?;
    if let Some(i) = color(&m.label) {
        m.label = LABELS[i].into()
    }
    Ok(m)
}
fn read_packet(p: &Path, host: &dyn Embedded) -> Result<Marks> {
    let e = ext(p);
    let x = sidecar(p);
    if RAW.contains(&e.as_str()) || x.is_file() {
        return match fs::read_to_string(x) {
            Ok(s) => parse(&s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Marks::default()),
            Err(e) => Err(err(e)),
        };
    }
    read_embedded(p, host)
}
pub fn read_embedded(p: &Path, host: &dyn Embedded) -> Result<Marks> {
    let e = ext(p);
    match e.as_str() {
        "jpg" | "jpeg" | "png" => {
            let mut b = vec![];
            let mut f = fs::File::open(p).map_err(err)?;
            if e == "png" {
                f.read_to_end(&mut b).map_err(err)?;
            } else {
                // Stop at the first complete header, even for very large camera JPEGs.
                while b.len() < 4 << 20 {
                    let count = (&mut f).take(128 << 10).read_to_end(&mut b).map_err(err)?;
                    if count == 0 || packet(&b, false).is_ok() {
                        break;
                    }
                }
            }
            packet(&b, e == "png")?
                .1
                .map(parse)
                .unwrap_or_else(|| Ok(Marks::default()))
        }
        "tif" | "tiff" | "psd" | "heif" | "heic" | "hif" => host.read_native(p),
        _ => Ok(Marks::default()),
    }
}
#[derive(Debug, PartialEq, Eq)]
enum WriteMode {
    Raw,
    Jpeg,
    Png,
    Native,
}

fn write_plan(
    p: &Path,
    exists: impl Fn(&Path) -> bool,
) -> io::Result<(WriteMode, std::path::PathBuf, std::path::PathBuf)> {
    let [adobe, filename] = sidecars(p);
    let mode = match ext(p).as_str() {
        e if RAW.contains(&e) => return Ok((WriteMode::Raw, adobe, filename)),
        "jpg" | "jpeg" => WriteMode::Jpeg,
        "png" => WriteMode::Png,
        "tiff" | "tif" | "heic" | "heif" | "hif" | "psd" => WriteMode::Native,
        e => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("Lossless write unavailable for {e}"),
            ))
        }
    };
    Ok((
        mode,
        p.to_owned(),
        preferred_sidecar([adobe, filename], exists),
    ))
}

pub fn write(p: &Path, m: &Marks, host: &dyn Embedded) -> Result<()> {
    editable(p)?;
    if !p.is_file() {
        return Err("Source missing".into());
    }
    let (mode, target, side) = write_plan(p, Path::exists).map_err(err)?;
    let raw = mode == WriteMode::Raw;
    editable(&target)?;
    let previous = match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_file() => Some(meta),
        Ok(_) => return Err("Invalid replacement target".into()),
        Err(e) if raw && e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    let date = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(err)?;
    // Stage the secondary packet before publishing either file.
    // A malformed packet aborts the whole operation.
    let mirror = match fs::symlink_metadata(&side) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
        Ok(meta) if !meta.is_file() => return Err("Invalid sidecar or symbolic link".into()),
        Ok(meta) => {
            editable(&side)?;
            let old = fs::read_to_string(&side).map_err(err)?;
            let mut f = tempfile::Builder::new()
                .prefix(".loupers-")
                .tempfile_in(side.parent().unwrap())
                .map_err(err)?;
            f.write_all(patch(&old, m, &date)?.as_bytes())
                .map_err(err)?;
            fs::set_permissions(f.path(), meta.permissions()).map_err(err)?;
            Some((f, old))
        }
    };
    let mut tmp = tempfile::Builder::new()
        .prefix(".loupers-")
        .suffix(&format!(".{}", ext(&target)))
        .tempfile_in(target.parent().unwrap())
        .map_err(err)?;
    if raw {
        let old = match fs::read_to_string(&target) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => EMPTY.into(),
            Err(e) => return Err(err(e)),
        };
        tmp.write_all(patch(&old, m, &date)?.as_bytes())
            .map_err(err)?;
        if parse(&fs::read_to_string(tmp.path()).map_err(err)?)? != *m {
            return Err("Sidecar verification failed".into());
        }
    } else {
        match mode {
            WriteMode::Jpeg | WriteMode::Png => tmp
                .write_all(&update_image(
                    fs::read(p).map_err(err)?,
                    mode == WriteMode::Png,
                    m,
                    &date,
                )?)
                .map_err(err)?,
            WriteMode::Native => host.copy_native(p, tmp.path(), m, &date)?,
            WriteMode::Raw => unreachable!(),
        }
        if read_embedded(tmp.path(), host)? != *m {
            return Err("Embedded XMP verification failed".into());
        }
    }
    let stamp = |m: fs::Metadata| (m.len(), m.modified().ok());
    if previous.clone().map(stamp) != target.metadata().ok().map(stamp) {
        return Err("File changed externally".into());
    }
    if let Some(meta) = &previous {
        fs::set_permissions(tmp.path(), meta.permissions()).map_err(err)?;
        host.preserve_attributes(&target, tmp.path())?;
    }
    fs::OpenOptions::new()
        .write(true)
        .open(tmp.path())
        .map_err(err)?
        .sync_all()
        .map_err(err)?;
    if let Some((f, old)) = &mirror {
        host.preserve_attributes(&side, f.path())?;
        f.as_file().sync_all().map_err(err)?;
        if fs::read_to_string(&side).map_err(err)? != *old {
            return Err("Sidecar changed externally".into());
        }
    }
    if previous.is_some() {
        tmp.persist(target).map_err(err)?;
    } else {
        tmp.persist_noclobber(target).map_err(err)?;
    }
    if let Some((f, _)) = mirror {
        f.persist(side)
            .map_err(|e| format!("Primary XMP saved, sidecar update failed: {e}"))?;
    }
    Ok(())
}
#[test]
fn private_tags() {
    let src = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:crs="urn:test" crs:Key="yes"><xmp:Label>Blue</xmp:Label><crs:Thing>untouched</crs:Thing></rdf:Description></rdf:RDF>"#;
    let out = patch(
        src,
        &Marks {
            rating: 5,
            label: "Red".into(),
        },
        "2026",
    )
    .unwrap();
    assert!(out.contains(r#"crs:Key="yes""#) && out.contains("<crs:Thing>untouched</crs:Thing>"));
    assert_eq!(parse(&out).unwrap().rating, 5)
}

#[test]
fn write_targets_without_disk() {
    for exists in [true, false] {
        assert_eq!(
            write_plan(Path::new("A.RAF"), |p| exists || p != Path::new("A.xmp")).unwrap(),
            (WriteMode::Raw, "A.xmp".into(), "A.RAF.xmp".into())
        );
        assert_eq!(
            write_plan(Path::new("A.jpg"), |p| exists || p != Path::new("A.xmp")).unwrap(),
            (
                WriteMode::Jpeg,
                "A.jpg".into(),
                if exists { "A.xmp" } else { "A.jpg.xmp" }.into()
            )
        );
    }
    assert_eq!(
        write_plan(Path::new("A.webp"), |_| false)
            .unwrap_err()
            .kind(),
        io::ErrorKind::Unsupported
    );
}
