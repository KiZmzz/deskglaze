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
    let mut state = seed | 1;
    let mut unit = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
    };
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
