use super::*;
use lru::LruCache;
pub const CAP: usize = 16 << 20;
pub struct Textures {
    items: LruCache<Key, TextureHandle>,
    pub bytes: usize,
    pub peak: usize,
    previews: LruCache<Key, TextureHandle>,
    preview_bytes: usize,
    full: Option<(Key, Vec2, Vec<(Rect, TextureHandle)>)>,
}
impl Default for Textures {
    fn default() -> Self {
        Self {
            items: LruCache::unbounded(),
            bytes: 0,
            peak: 0,
            previews: LruCache::unbounded(),
            preview_bytes: 0,
            full: None,
        }
    }
}
impl Textures {
    pub fn has(&self, k: Key) -> bool {
        match k.1 {
            THUMB => self.items.contains(&k),
            FULL => self.full.as_ref().is_some_and(|x| x.0 == k),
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
    pub fn release_full(&mut self, id: Option<PhotoId>) {
        if self.full.as_ref().is_some_and(|x| Some(x.0 .0) != id) {
            self.full = None
        }
    }
    pub fn full(&self, id: PhotoId) -> Option<(Vec2, &[(Rect, TextureHandle)])> {
        self.full
            .as_ref()
            .filter(|x| x.0 .0 == id)
            .map(|x| (x.1, x.2.as_slice()))
    }
    pub fn put(&mut self, ctx: &Context, k: Key, size: [usize; 2], b: &[u8]) {
        if self.has(k) {
            return;
        }
        let upload = |sz, data: &[u8]| {
            ctx.load_texture(
                "photo",
                ColorImage::from_rgba_unmultiplied(sz, data),
                TextureOptions::LINEAR,
            )
        };
        if k.1 == FULL {
            let [w, h] = size;
            let mut tiles = vec![];
            let tile = ctx.input(|i| i.max_texture_side).min(4096);
            for y in (0..h).step_by(tile) {
                for x in (0..w).step_by(tile) {
                    let tw = (w - x).min(tile);
                    let th = (h - y).min(tile);
                    let mut pixels = Vec::with_capacity(tw * th * 4);
                    for row in y..y + th {
                        let start = (row * w + x) * 4;
                        pixels.extend_from_slice(&b[start..start + 4 * tw]);
                    }
                    tiles.push((
                        Rect::from_min_max(
                            pos2(x as f32 / w as f32, y as f32 / h as f32),
                            pos2((x + tw) as f32 / w as f32, (y + th) as f32 / h as f32),
                        ),
                        upload([tw, th], &pixels),
                    ));
                }
            }
            self.full = Some((k, vec2(w as f32, h as f32), tiles));
            return;
        }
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
