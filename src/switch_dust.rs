//! Wisp SwitcherCloseDust / CloseDissolveOverlay 的逻辑点参数。生成只在关闭时进行。
pub const LIMIT: usize = 6;
pub const END: f32 = 0.215;

#[derive(Debug, PartialEq)]
pub struct Grain {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    size: f32,
    delay: f32,
    life: f32,
    peak: f32,
    pub bright: bool,
}
impl Grain {
    pub fn sample(&self, seconds: f32) -> Option<(f32, f32, f32, f32)> {
        let t = ((seconds - self.delay) / self.life).max(0.);
        if t >= 1. {
            return None;
        }
        // 复用 Wisp 的五个透明度关键帧，逐帧只做线性插值。
        let (at, a, b, inv) = if t < 0.12 {
            (0., 1., 0.815, 1. / 0.12)
        } else if t < 0.35 {
            (0.12, 0.815, 0.502, 1. / 0.23)
        } else if t < 0.65 {
            (0.35, 0.502, 0.186, 1. / 0.30)
        } else {
            (0.65, 0.186, 0., 1. / 0.35)
        };
        let alpha = self.peak * (a + (b - a) * (t - at) * inv);
        let k = t * (1.68 - t * (0.36 + 0.32 * t));
        Some((self.x + self.dx * k, self.y + self.dy * k, self.size * (1. - 0.16 * k), alpha.max(0.)))
    }
}

pub fn field(w: f32, h: f32, seed: u64) -> Vec<Grain> {
    if w <= 8. || h <= 8. {
        return vec![];
    }
    let mut unit = random(seed);
    let n = ((w * h / 70.) as usize).clamp(90, 340);
    (0..n)
        .map(|_| {
            let size = 3.2 + 1.2 * unit();
            let r = size * 0.5;
            let x = (unit() * w).clamp(r, w - r);
            let y = (unit() * h).clamp(r, h - r);
            let d = 4. * unit();
            let (sin, cos) = (unit() * std::f32::consts::TAU).sin_cos();
            let dx = (x + cos * d).clamp(r, w - r) - x;
            let dy = (y + sin * d).clamp(r, h - r) - y;
            let u = (x * 0.17 + y * 0.31 + size * 1.7).sin().abs();
            Grain {
                x,
                y,
                dx,
                dy,
                size,
                life: 0.15 + 0.04 * unit(),
                delay: 0.025 * unit(),
                peak: 0.32 + 0.40 * u,
                bright: u > 0.82,
            }
        })
        .collect()
}

/// 画面碎片。时间按整段动画归一到 0..1，从左往右依次碎开。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shard {
    pub x: f32,
    pub y: f32,
    dx: f32,
    dy: f32,
    delay: f32,
    life: f32,
}
/// 碎片最远飘出卡片的距离，重绘范围按它留边
pub const REACH: f32 = 34.;
const SWEEP: f32 = 0.56;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shatter {
    pub cell: f32,
    pub shards: Vec<Shard>,
}
impl Shatter {
    pub fn new(w: f32, h: f32, budget: usize, seed: u64) -> Self {
        if w <= 8. || h <= 8. {
            return Self { cell: 1., shards: vec![] };
        }
        let cell = (w * h / budget as f32).sqrt().max(3.5);
        let (cols, rows) = ((w / cell).ceil() as usize, (h / cell).ceil() as usize);
        let mut unit = random(seed);
        let shards = (0..cols * rows)
            .map(|i| {
                let (x, y) = ((i % cols) as f32 * cell, (i / cols) as f32 * cell);
                // 相邻几行用同一股气流，散开时像被风带走，而不是各自乱跳
                let wind = (y * 0.07 + x * 0.025).sin();
                let life = 0.24 + 0.10 * unit();
                Shard {
                    x,
                    y,
                    dx: 8. + 22. * unit(),
                    dy: wind * 9. - 14. * unit() + 4.,
                    delay: (SWEEP * x / w + 0.10 * unit()).min(1. - life),
                    life,
                }
            })
            .collect();
        Self { cell, shards }
    }
    /// 这个横坐标右边的画面还完全没碎，可以整块画
    pub fn intact(&self, w: f32, t: f32) -> f32 {
        ((t.max(0.) / SWEEP * w / self.cell).ceil() * self.cell).min(w)
    }
}
impl Shard {
    /// (位移 x, 位移 y, 缩放, 透明度)
    pub fn sample(&self, t: f32) -> Option<(f32, f32, f32, f32)> {
        let p = ((t - self.delay) / self.life).max(0.);
        if p >= 1. {
            return None;
        }
        let k = p * p * (3. - 2. * p);
        Some((self.dx * k, self.dy * k, 1. - 0.62 * k, 1. - p * p))
    }
}
fn random(seed: u64) -> impl FnMut() -> f32 {
    let mut state = seed | 1;
    move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
    }
}

// 预乘 BGRA。32×32 径向渐变只上传一次，所有卡片共享。
pub fn texture(rgb: [u8; 3]) -> [u8; 4096] {
    let mut px = [0; 4096];
    for (i, p) in px.chunks_exact_mut(4).enumerate() {
        let r = ((i % 32) as f32 - 15.5).hypot((i / 32) as f32 - 15.5) / 16.;
        // 32px 贴图缩至 3–4 个逻辑点时，双线性采样可能落在中心两侧。
        let a = if r < 0.38 {
            0.92 - 0.28 * r / 0.38
        } else if r < 0.68 {
            0.64 - 0.54 * (r - 0.38) / 0.30
        } else {
            0.10 * (1. - r).max(0.) / 0.32
        };
        p[0] = (rgb[2] as f32 * a).round() as u8;
        p[1] = (rgb[1] as f32 * a).round() as u8;
        p[2] = (rgb[0] as f32 * a).round() as u8;
        p[3] = (255. * a).round() as u8;
    }
    px
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shatter_sweeps_and_ends_inside_reach() {
        let (w, h) = (216., 122.);
        let s = Shatter::new(w, h, 800, 9);
        assert_eq!(s, Shatter::new(w, h, 800, 9));
        assert!((700..=1000).contains(&s.shards.len()));
        assert!(Shatter::new(4., 90., 800, 1).shards.is_empty());
        for n in 0..=100 {
            let t = n as f32 / 100.;
            let edge = s.intact(w, t);
            for q in &s.shards {
                // 整块画的那一侧不能有已经动起来的碎片，否则会画两遍
                if q.x >= edge - 0.01 && edge < w {
                    assert_eq!(q.sample(t), Some((0., 0., 1., 1.)));
                }
                if let Some((dx, dy, k, a)) = q.sample(t) {
                    assert!(dx.abs() <= REACH && dy.abs() <= REACH && k > 0.3 && (0.0..=1.).contains(&a));
                }
            }
        }
        assert!(s.shards.iter().all(|q| q.sample(1.001).is_none()));
        // 1 秒的动画过半时左边已散、右边还在，看得出过程
        assert!(s.shards.iter().filter(|q| q.sample(0.5).is_some()).count() * 3 > s.shards.len());
    }
    #[test]
    fn density() {
        assert!(field(0., 80., 1).is_empty());
        assert_eq!(field(32., 32., 1).len(), 90);
        assert_eq!(field(150., 112., 1).len(), 240);
        assert_eq!(field(260., 112., 1).len(), 340);
        assert_eq!(field(150., 112., 7), field(150., 112., 7));
    }
    #[test]
    fn trajectory() {
        for seed in 0..LIMIT {
            for p in field(210., 126., seed as u64) {
                assert!((0.15..=0.19).contains(&p.life) && p.delay <= 0.025);
                assert!(p.dx.hypot(p.dy) <= 4.0001);
                assert!((3.2..=4.4).contains(&p.size));
                let mut prev = 1.;
                for n in 0..=215 {
                    if let Some((x, y, size, a)) = p.sample(n as f32 / 1000.) {
                        assert!(
                            x >= size / 2. - 0.001
                                && x + size / 2. <= 210.001
                                && y >= size / 2. - 0.001
                                && y + size / 2. <= 126.001
                        );
                        assert!(a <= prev && a >= 0.);
                        prev = a;
                    }
                }
                assert!(p.sample(END).is_none());
            }
        }
    }
    #[test]
    fn soft_edges() {
        let t = texture([250, 250, 255]);
        assert_eq!(t[3], 0);
        assert!(t[(16 * 32 + 16) * 4 + 3] > 190);
        assert!(t.chunks_exact(4).all(|p| p[..3].iter().all(|&c| c <= p[3])));
    }
}
