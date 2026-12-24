use super::*;
use lru::LruCache;
pub const CAP: usize = 16 << 20;
struct Upload {
    id: PhotoId,
    img: DecodedImage,
    y: usize,
    tiles: Vec<(Rect, TextureHandle)>,
}
pub struct Textures {
    upload: Option<Upload>,
    items: LruCache<Key, TextureHandle>,
    thumb_budget: usize,
    pub bytes: usize,
    pub peak: usize,
    previews: LruCache<Key, TextureHandle>,
    preview_bytes: usize,
    full: HashMap<PhotoId, (Vec2, Vec<(Rect, TextureHandle)>)>,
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
            full: HashMap::new(),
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
                .filter_map(|(&key, t)| (t.byte_size() > budget).then_some(key))
                .collect();
            for key in oversized {
                self.bytes -= self.items.pop(&key).unwrap().byte_size();
            }
        }
        self.thumb_budget = budget;
    }
    pub fn has(&self, k: Key) -> bool {
        match k.1 {
            THUMB => self.items.contains(&k),
            FULL => self.full.contains_key(&k.0),
            _ => self.previews.contains(&k),
        }
    }
    pub fn get(&mut self, k: Key) -> Option<TextureHandle> {
        if k.1 == THUMB {
            self.items.get(&k)
        } else {
            self.previews.get(&k)
        }
        .cloned()
    }
    pub fn release_full(&mut self, ids: &[PhotoId]) {
        if self.upload.as_ref().is_some_and(|u| !ids.contains(&u.id)) {
            self.upload = None
        }
        self.full.retain(|k, _| ids.contains(k))
    }
    pub fn full(&self, id: PhotoId) -> Option<(Vec2, &[(Rect, TextureHandle)])> {
        self.full.get(&id).map(|x| (x.0, x.1.as_slice()))
    }
    pub fn uploading(&self) -> bool {
        self.upload.is_some()
    }
    pub fn start_full(&mut self, id: PhotoId, img: DecodedImage) {
        self.upload = Some(Upload {
            id,
            img,
            y: 0,
            tiles: Vec::new(),
        });
    }
    pub fn pump(&mut self, ctx: &Context) {
        let Some(mut pending) = self.upload.take() else {
            return;
        };
        let img = &pending.img;
        let (w, h) = (img.width as usize, img.height as usize);
        let side = ctx.input(|i| i.max_texture_side).max(1);
        // Bound each frame's egui texture delta to 8 MiB. Convert directly
        // from source rows, with no separate RGBA scratch tile.
        let y = pending.y;
        let th = (h - y).min(side).min(((2 << 20) / w).max(1));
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
            self.full
                .insert(pending.id, (vec2(w as f32, h as f32), pending.tiles));
        }
    }
    pub fn put(&mut self, ctx: &Context, k: Key, size: [usize; 2], b: &[u8]) {
        if self.has(k) {
            return;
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
            (&mut self.previews, &mut self.preview_bytes, 48 << 20)
        };
        if b.len() > limit {
            return;
        }
        while *used + b.len() > limit {
            *used -= cache.pop_lru().unwrap().1.byte_size()
        }
        let t = upload(size, b);
        *used += t.byte_size();
        cache.put(k, t);
        self.peak = self.peak.max(self.bytes);
    }
    pub fn clear(&mut self) {
        let peak = self.peak;
        *self = Self::default();
        self.peak = peak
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
