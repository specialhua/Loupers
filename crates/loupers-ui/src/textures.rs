use super::*;
use lru::LruCache;
pub const CAP: usize = 16 << 20;
pub const PREVIEW_CAP: usize = 24 << 20;
/// Multi-photo FullRes texture residency budget (e.g. up to 4x 13 MP or 2x 26 MP).
pub const FULL_CAP: usize = 256 << 20;
/// Explicit single-photo exception ceiling (~134 MP RGBA) when no other FullRes is resident.
pub const FULL_SINGLE_MAX: usize = 512 << 20;
const UPLOAD_PIXELS_PER_FRAME: usize = 1 << 20;
#[derive(Debug, PartialEq, Eq)]
pub enum StartFull {
    Accepted { evicted: Vec<PhotoId> },
    Deferred,
    ExceedsSingleLimit(usize),
}
struct Upload {
    source: Source,
    id: PhotoId,
    img: DecodedImage,
    y: usize,
    tiles: Vec<(Rect, TextureHandle)>,
}
struct FullEntry {
    source: Source,
    size: Vec2,
    bytes: usize,
    tiles: Vec<(Rect, TextureHandle)>,
}
pub struct Textures {
    upload: Option<Upload>,
    items: LruCache<Key, (TextureHandle, Source)>,
    thumb_budget: usize,
    pub bytes: usize,
    pub peak: usize,
    previews: LruCache<Key, (TextureHandle, Source)>,
    preview_bytes: usize,
    stale: HashSet<Key>,
    full: LruCache<PhotoId, FullEntry>,
    full_bytes: usize,
    full_peak_bytes: usize,
}
impl Default for Textures {
    fn default() -> Self {
        Self {
            upload: None,
            items: LruCache::unbounded(),
            thumb_budget: CAP,
            bytes: 0,
            peak: 0,
            previews: LruCache::unbounded(),
            preview_bytes: 0,
            stale: HashSet::new(),
            full: LruCache::unbounded(),
            full_bytes: 0,
            full_peak_bytes: 0,
        }
    }
}
impl Textures {
    // An ultrawide grid can show more than 64 square Thumb256s at once.
    // Budget the GPU copies only. Keep original pixels in the RAM cache.
    pub fn reserve_grid(&mut self, slots: usize) {
        let budget = if slots <= 64 {
            CAP
        } else {
            (CAP / slots).max(4)
        };
        if budget < self.thumb_budget {
            let oversized: Vec<_> = self
                .items
                .iter()
                .filter_map(|(&key, t)| (t.0.byte_size() > budget).then_some(key))
                .collect();
            for key in oversized {
                self.bytes -= self.items.pop(&key).unwrap().0.byte_size();
            }
        }
        self.thumb_budget = budget;
    }
    pub fn has(&self, k: Key) -> bool {
        match k.1 {
            THUMB => self.items.contains(&k),
            FULL => self.full.contains(&k.0),
            _ => self.previews.contains(&k) && !self.stale.contains(&k),
        }
    }
    pub fn get(&mut self, k: Key) -> Option<TextureHandle> {
        if k.1 == THUMB {
            self.items.get(&k)
        } else {
            self.previews.get(&k)
        }
        .map(|v| v.0.clone())
    }
    pub fn displayed(&self, id: PhotoId) -> Option<(Source, Vec2)> {
        if let Some(entry) = self.full.peek(&id) {
            return Some((entry.source, entry.size));
        }
        self.previews
            .peek(&(id, PREVIEW))
            .or_else(|| self.items.peek(&(id, THUMB)))
            .map(|(t, s)| (*s, t.size_vec2()))
    }
    // Keep screen-size previews drawable until their replacements arrive, including
    // when the requested source fails. Never keep the old RAW detail during a switch.
    pub fn change_raw_source(&mut self) {
        self.stale = self
            .previews
            .iter()
            .filter_map(|(&k, (_, source))| {
                (k.1 == PREVIEW && *source != Source::Rendered).then_some(k)
            })
            .collect();
        let mut keep: Vec<_> = self
            .full
            .iter()
            .filter_map(|(&id, entry)| (entry.source == Source::Rendered).then_some(id))
            .collect();
        if let Some(upload) = &self.upload {
            if upload.source == Source::Rendered {
                keep.push(upload.id);
            }
        }
        self.release_full(&keep);
    }
    pub fn discard_sensor(&mut self, id: PhotoId) {
        if self.upload.as_ref().is_some_and(|u| u.id == id) {
            self.upload = None;
        }
        if self
            .full
            .peek(&id)
            .is_some_and(|e| e.source == Source::Sensor)
        {
            self.full_bytes -= self.full.pop(&id).unwrap().bytes;
        }
    }
    pub fn retain_previews(&mut self, keep: impl Fn(PhotoId) -> bool) {
        let stale: Vec<_> = self
            .previews
            .iter()
            .filter_map(|(&k, _)| (!keep(k.0)).then_some(k))
            .collect();
        for k in stale {
            self.stale.remove(&k);
            self.preview_bytes -= self.previews.pop(&k).unwrap().0.byte_size();
        }
    }
    pub fn release_full(&mut self, ids: &[PhotoId]) {
        if self.upload.as_ref().is_some_and(|u| !ids.contains(&u.id)) {
            self.upload = None
        }
        let drop_ids: Vec<_> = self
            .full
            .iter()
            .filter_map(|(&k, _)| (!ids.contains(&k)).then_some(k))
            .collect();
        for id in drop_ids {
            if let Some(entry) = self.full.pop(&id) {
                self.full_bytes = self.full_bytes.saturating_sub(entry.bytes);
            }
        }
    }
    pub fn full(&self, id: PhotoId) -> Option<(Vec2, &[(Rect, TextureHandle)])> {
        self.full.peek(&id).map(|x| (x.size, x.tiles.as_slice()))
    }
    pub fn full_bytes(&self) -> usize {
        self.full_bytes
    }
    pub fn full_peak_bytes(&self) -> usize {
        self.full_peak_bytes
    }
    pub fn uploading(&self) -> bool {
        self.upload.is_some()
    }
    fn evict_lru_except(&mut self, keep: Option<PhotoId>, incoming: usize) -> Vec<PhotoId> {
        let mut evicted = Vec::new();
        while self.full_bytes.saturating_add(incoming) > FULL_CAP {
            let candidate = self
                .full
                .iter()
                .rev()
                .find_map(|(&k, _)| (Some(k) != keep).then_some(k));
            let Some(victim) = candidate else {
                break;
            };
            if let Some(entry) = self.full.pop(&victim) {
                self.full_bytes = self.full_bytes.saturating_sub(entry.bytes);
                evicted.push(victim);
            }
        }
        evicted
    }
    #[cfg(test)]
    pub fn start_full(
        &mut self,
        id: PhotoId,
        img: DecodedImage,
        protected: Option<PhotoId>,
    ) -> StartFull {
        self.start_detail(id, img, protected, Source::Rendered)
    }
    pub fn start_detail(
        &mut self,
        id: PhotoId,
        img: DecodedImage,
        protected: Option<PhotoId>,
        source: Source,
    ) -> StartFull {
        let incoming = (img.width as usize)
            .saturating_mul(img.height as usize)
            .saturating_mul(4);
        if incoming > FULL_SINGLE_MAX {
            return StartFull::ExceedsSingleLimit(incoming);
        }
        let existing_bytes = self.full.peek(&id).map_or(0, |e| e.bytes);
        let projected = self.full_bytes.saturating_sub(existing_bytes);
        // If another tile is currently focused/protected, never evict it for an
        // unfocused tile; defer the unfocused tile so Compare stays on Preview
        // instead of entering an infinite evict/re-decode loop.
        if let Some(prot) = protected.filter(|&p| p != id) {
            if let Some(prot_entry) = self.full.peek(&prot) {
                if prot_entry.bytes.saturating_add(incoming) > FULL_CAP {
                    return StartFull::Deferred;
                }
            }
        }
        // Keep existing detail visible during a replacement upload when it fits.
        if self.full_bytes.saturating_add(incoming) > FULL_CAP {
            if let Some(old) = self.full.pop(&id) {
                self.full_bytes -= old.bytes;
            }
        }
        let evicted = if projected.saturating_add(incoming) > FULL_CAP {
            let keep = protected.filter(|&p| p != id);
            self.evict_lru_except(keep, incoming)
        } else {
            Vec::new()
        };
        self.upload = Some(Upload {
            source,
            id,
            img,
            y: 0,
            tiles: Vec::new(),
        });
        StartFull::Accepted { evicted }
    }
    pub fn pump(&mut self, ctx: &Context) {
        let Some(mut pending) = self.upload.take() else {
            return;
        };
        let img = &pending.img;
        let (w, h) = (img.width as usize, img.height as usize);
        let side = ctx.input(|i| i.max_texture_side).max(1);
        // Bound each frame's egui texture delta to 4 MiB. Convert directly
        // from source rows, with no separate RGBA scratch tile.
        let y = pending.y;
        let th = (h - y)
            .min(side)
            .min((UPLOAD_PIXELS_PER_FRAME / w.max(1)).max(1));
        for x in (0..w).step_by(side) {
            let tw = (w - x).min(side);
            let mut pixels = Vec::with_capacity(tw * th);
            for row in y..y + th {
                let start = (row * w + x) * 4;
                pixels.extend(
                    img.rgba8[start..start + tw * 4]
                        .chunks_exact(4)
                        .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])),
                );
            }
            let tile = ctx.load_texture(
                "detail",
                ColorImage {
                    size: [tw, th],
                    pixels,
                },
                TextureOptions::LINEAR,
            );
            pending.tiles.push((
                Rect::from_min_max(
                    pos2(x as f32 / w as f32, y as f32 / h as f32),
                    pos2((x + tw) as f32 / w as f32, (y + th) as f32 / h as f32),
                ),
                tile,
            ))
        }
        pending.y += th;
        if pending.y < h {
            self.upload = Some(pending);
            ready(ctx)
        } else {
            let bytes: usize = pending.tiles.iter().map(|(_, t)| t.byte_size()).sum();
            if let Some(old) = self.full.put(
                pending.id,
                FullEntry {
                    source: pending.source,
                    size: vec2(w as f32, h as f32),
                    bytes,
                    tiles: pending.tiles,
                },
            ) {
                self.full_bytes = self.full_bytes.saturating_sub(old.bytes);
            }
            self.full_bytes += bytes;
            self.full_peak_bytes = self.full_peak_bytes.max(self.full_bytes);
        }
    }
    #[cfg(test)]
    pub fn put(&mut self, ctx: &Context, k: Key, size: [usize; 2], b: &[u8]) {
        self.put_source(ctx, k, size, b, Source::Rendered)
    }
    pub fn put_source(
        &mut self,
        ctx: &Context,
        k: Key,
        size: [usize; 2],
        b: &[u8],
        source: Source,
    ) {
        if self.has(k) {
            return;
        }
        if self.stale.remove(&k) {
            if let Some((t, _)) = self.previews.pop(&k) {
                self.preview_bytes -= t.byte_size();
            }
        }
        let scaled;
        let (size, b) = if k.1 == THUMB && b.len() > self.thumb_budget {
            let [w, h] = size;
            let ratio = (self.thumb_budget as f64 / b.len() as f64).sqrt();
            let width = ((w as f64 * ratio) as usize).clamp(1, self.thumb_budget / 4);
            let height = ((h as f64 * ratio) as usize).clamp(1, self.thumb_budget / 4 / width);
            let mut pixels = Vec::with_capacity(width * height * 4);
            for y in 0..height {
                let row = (2 * y + 1) * h / (2 * height);
                for x in 0..width {
                    let col = (2 * x + 1) * w / (2 * width);
                    let start = 4 * (row * w + col);
                    pixels.extend_from_slice(&b[start..start + 4]);
                }
            }
            scaled = pixels;
            ([width, height], scaled.as_slice())
        } else {
            (size, b)
        };
        let upload = |sz, data: &[u8]| {
            ctx.load_texture(
                "photo",
                ColorImage::from_rgba_unmultiplied(sz, data),
                TextureOptions::LINEAR,
            )
        };
        let (cache, used, limit) = if k.1 == THUMB {
            (&mut self.items, &mut self.bytes, CAP)
        } else {
            (&mut self.previews, &mut self.preview_bytes, PREVIEW_CAP)
        };
        if b.len() > limit {
            return;
        }
        while *used + b.len() > limit {
            let (key, (t, _)) = cache.pop_lru().unwrap();
            self.stale.remove(&key);
            *used -= t.byte_size()
        }
        let t = upload(size, b);
        *used += t.byte_size();
        cache.put(k, (t, source));
        self.peak = self.peak.max(self.bytes);
    }
    pub fn clear(&mut self) {
        let peak = self.peak;
        let full_peak = self.full_peak_bytes;
        *self = Self::default();
        self.peak = peak;
        self.full_peak_bytes = full_peak;
    }
}
#[test]
fn texture_budget() {
    let ctx = Context::default();
    let mut t = Textures::default();
    let b = vec![0; 1024 * 1024 * 4];
    for i in 0..4 {
        t.put(&ctx, (i, THUMB), [1024, 1024], &b)
    }
    t.get((0, THUMB));
    t.put(&ctx, (6, THUMB), [1024, 1024], &b);
    assert!(t.has((0, THUMB)));
    assert!(!t.has((1, THUMB)));
    assert_eq!(t.bytes, CAP);
    t.clear();
    assert_eq!(t.bytes, 0)
}

#[test]
fn wide_grid_keeps_visible_textures_resident() {
    let ctx = Context::default();
    let mut t = Textures::default();
    let b = vec![128; 256 * 256 * 4];
    t.put(&ctx, (0, THUMB), [256, 256], &b);
    t.reserve_grid(180);
    for i in 0..180 {
        t.put(&ctx, (i, THUMB), [256, 256], &b);
    }
    assert!(t.peak <= CAP);
    assert!((0..180).all(|i| t.has((i, THUMB))));
}

#[test]
fn full_texture_budget_and_single_exception_policy() {
    let ctx = Context::default();
    let mut t = Textures::default();
    let make = |w: u32, h: u32| DecodedImage {
        width: w,
        height: h,
        rgba8: vec![255; (w * h * 4) as usize],
    };
    let finish = |t: &mut Textures| {
        while t.uploading() {
            t.pump(&ctx);
        }
    };

    // 1. Multi-photo LRU eviction stays within FULL_CAP (256 MiB).
    for id in 1..=8 {
        let res = t.start_full(id, make(4096, 2560), Some(id));
        assert!(matches!(res, StartFull::Accepted { .. }));
        finish(&mut t);
        assert!(t.has((id, FULL)));
        assert!(t.full_bytes() <= FULL_CAP);
    }
    assert!(t.full_peak_bytes() <= FULL_CAP);
    assert!(!t.has((1, FULL)));
    assert!(t.has((8, FULL)));
    t.release_full(&[]);
    assert_eq!(t.full_bytes(), 0);

    // 2. Two 40 MP (~163 MB) tiles: focused tile 10 stays protected; unfocused tile 11 is deferred.
    assert_eq!(
        t.start_full(10, make(8000, 5100), Some(10)),
        StartFull::Accepted { evicted: vec![] }
    );
    finish(&mut t);
    assert_eq!(
        t.start_full(11, make(8000, 5100), Some(10)),
        StartFull::Deferred
    );
    assert!(t.has((10, FULL)) && !t.has((11, FULL)));
    // Focusing tile 11 evicts tile 10 cleanly and reports evicted=[10].
    assert_eq!(
        t.start_full(11, make(8000, 5100), Some(11)),
        StartFull::Accepted { evicted: vec![10] }
    );
    finish(&mut t);
    assert!(!t.has((10, FULL)) && t.has((11, FULL)));
    t.release_full(&[]);

    // 3. Explicit single-image exception (> FULL_CAP, <= FULL_SINGLE_MAX) is allowed when alone,
    // while > FULL_SINGLE_MAX is rejected explicitly rather than silently dropped.
    assert_eq!(
        t.start_full(20, make(10000, 7000), Some(20)), // 280 MB (> 256 MiB, <= 512 MiB)
        StartFull::Accepted { evicted: vec![] }
    );
    finish(&mut t);
    assert!(t.has((20, FULL)));
    t.release_full(&[]);
    assert_eq!(
        t.start_full(
            21,
            DecodedImage {
                width: 16384,
                height: 16384,
                rgba8: vec![],
            },
            Some(21),
        ),
        StartFull::ExceedsSingleLimit(16384 * 16384 * 4)
    );
}
