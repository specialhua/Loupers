use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};
const MAX: u64 = 32 << 20;
struct Reader {
    f: File,
    len: u64,
    left: u64,
    best: (u64, u64),
    area: u64,
    orientation: u8,
}
fn be(b: &[u8]) -> u32 {
    u32::from_be_bytes(b[..4].try_into().unwrap())
}
impl Reader {
    fn read(&mut self, p: u64, n: u64) -> io::Result<Vec<u8>> {
        if n > self.left || p > self.len || n > self.len - p {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.left -= n;
        self.f.seek(SeekFrom::Start(p))?;
        let mut b = vec![0; n as usize];
        self.f.read_exact(&mut b)?;
        Ok(b)
    }
    fn candidate(&mut self, p: u64, n: u64) {
        if n >= 4
            && n <= MAX
            && p <= self.len
            && n <= self.len - p
            && self.read(p, 3).is_ok_and(|b| b == [255, 216, 255])
        {
            // Compressed byte length alone can rank a noisy thumbnail above a preview.
            if self.best.1 == 0 {
                self.best = (p, n);
                return;
            }
            let dims = |f: &mut File, offset: u64, len: u64| -> Option<u64> {
                f.seek(SeekFrom::Start(offset)).ok()?;
                let mut d = jpeg_decoder::Decoder::new(std::io::BufReader::new(
                    f.take(len.min(512 * 1024)),
                ));
                d.read_info().ok()?;
                let info = d.info()?;
                Some(info.width as u64 * info.height as u64)
            };
            if self.area == 0 {
                self.area = dims(&mut self.f, self.best.0, self.best.1).unwrap_or(0)
            }
            let area = dims(&mut self.f, p, n).unwrap_or(0);
            if (area, n) > (self.area, self.best.1) {
                self.area = area;
                self.best = (p, n)
            }
        }
    }
    fn tiff(&mut self, h: &[u8]) -> io::Result<()> {
        let le = &h[..2] == b"II";
        let short = |b: &[u8]| {
            if le {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                u16::from_be_bytes([b[0], b[1]])
            }
        };
        let long = |b: &[u8]| {
            if le {
                u32::from_le_bytes(b[..4].try_into().unwrap())
            } else {
                be(b)
            }
        };
        if !matches!(short(&h[2..]), 42 | 0x4f52 | 0x5352 | 85) {
            return Ok(());
        }
        let mut todo = vec![long(&h[4..])];
        let mut seen = vec![];
        while let Some(p) = todo.pop() {
            if p == 0 || seen.contains(&p) {
                continue;
            }
            if seen.len() >= 32 {
                break;
            }
            seen.push(p);
            let n = short(&self.read(p as u64, 2)?) as usize;
            if n > 4096 {
                break;
            }
            let d = self.read(p as u64 + 2, (n * 12 + 4) as u64)?;
            todo.push(long(&d[n * 12..]));
            let (mut off, mut size, mut strip, mut bytes) = (0, 0, 0, 0);
            for e in d.chunks_exact(12) {
                let (tag, ty, count) = (short(e), short(&e[2..]), long(&e[4..]));
                let val = long(&e[8..]);
                if tag == 330 && ty == 4 && (2..=32).contains(&count) {
                    for b in self.read(val as u64, count as u64 * 4)?.chunks_exact(4) {
                        todo.push(long(b))
                    }
                }
                if tag == 46 && ty == 7 {
                    self.candidate(val as u64, count as u64)
                }
                if count != 1 || !matches!(ty, 3 | 4 | 13) {
                    continue;
                }
                let v = if ty == 3 { short(&e[8..]) as u32 } else { val };
                match tag {
                    274 if self.orientation == 0 && (1..=8).contains(&v) => {
                        self.orientation = v as u8
                    }
                    330 | 34665 => todo.push(v),
                    513 => off = v,
                    514 => size = v,
                    273 => strip = v,
                    279 => bytes = v,
                    _ => {}
                }
            }
            self.candidate(off as u64, size as u64);
            self.candidate(strip as u64, bytes as u64);
        }
        Ok(())
    }
    fn boxes(&mut self, mut p: u64, end: u64, depth: u8) -> io::Result<()> {
        if depth > 6 {
            return Ok(());
        }
        while end - p >= 8 {
            let h = self.read(p, 8)?;
            let mut start = p + 8;
            let n = match be(&h) {
                0 => end - p,
                1 => {
                    if end - p < 16 {
                        break;
                    }
                    start += 8;
                    u64::from_be_bytes(self.read(p + 8, 8)?.try_into().unwrap())
                }
                v => v as u64,
            };
            if n < start - p || n > end - p {
                break;
            }
            let stop = p + n;
            match &h[4..] {
                b"moov" => self.boxes(start, stop, depth + 1)?,
                b"uuid" if stop - start >= 24 => {
                    self.boxes(start + 16, stop, depth + 1)?;
                    self.boxes(start + 24, stop, depth + 1)?
                }
                b"THMB" | b"PRVW" if stop - start >= 16 => {
                    self.candidate(start + 16, stop - start - 16)
                }
                _ => (),
            }
            p = stop
        }
        Ok(())
    }
}
pub fn embedded(path: &Path) -> io::Result<(Option<Vec<u8>>, u8)> {
    let f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut r = Reader {
        f,
        len,
        left: 512 * 1024,
        best: (0, 0),
        area: 0,
        orientation: 0,
    };
    let h = r.read(0, 8)?;
    if &h[..2] == b"II" || &h[..2] == b"MM" {
        r.tiff(&h)?
    } else if &h[..8] == b"FUJIFILM" {
        let d = r.read(84, 8)?;
        r.candidate(be(&d) as u64, be(&d[4..]) as u64)
    } else if &h[4..] == b"ftyp" {
        r.boxes(0, len, 0)?
    }
    let (p, n) = r.best;
    r.left = MAX;
    Ok((
        if n > 0 { Some(r.read(p, n)?) } else { None },
        r.orientation,
    ))
}
