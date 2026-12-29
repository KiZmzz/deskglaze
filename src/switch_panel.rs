//! Wisp 的窗口网格和独立应用筛选条。外框只随屏幕和设置变化，筛选时不跳动。
use super::*;
use crate::gfx::{rgba, Al, Gfx, C};
use crate::popup::M;

pub(super) struct Grid {
    pub cols: usize,
    rows: usize,
    width: f32,
    height: f32,
    cw: f32,
    ch: f32,
    dock: f32,
}
impl Grid {
    pub fn size(&self) -> usize {
        self.cols * self.rows
    }
    pub(super) fn positions(&self, s: &Session) -> Vec<((isize, u32), R)> {
        let start = s.model.index / self.size() * self.size();
        s.model
            .visible
            .iter()
            .skip(start)
            .take(self.size())
            .enumerate()
            .map(|(i, &idx)| {
                let c = &s.model.cards[idx];
                ((c.hwnd, c.pid), self.card_rect(s, i, c.hwnd))
            })
            .collect()
    }
    fn card_rect(&self, s: &Session, i: usize, h: isize) -> R {
        s.shifts.iter().find(|(id, _)| *id == h).map_or_else(|| self.slot(i), |(_, m)| m.rect())
    }
    /// 选框在 r 时会改变样子的范围：选框自己，加上它压到的卡片
    pub(super) fn touched(&self, r: R) -> R {
        let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        for q in (0..self.size()).map(|i| self.slot(i)).filter(|q| cover(r, *q) > 0.) {
            (x0, y0) = (x0.min(q.x), y0.min(q.y));
            (x1, y1) = (x1.max(q.x + q.w), y1.max(q.y + q.h));
        }
        R::new(x0, y0, x1 - x0, y1 - y0).inset(-22.)
    }
    pub(super) fn slot(&self, i: usize) -> R {
        R::new(
            M + 28. + (i % self.cols) as f32 * self.cw,
            M + 70. + (i / self.cols) as f32 * self.ch,
            self.cw - 14.,
            self.ch - 14.,
        )
    }
}

/// 选框盖住了这张卡片的几成
fn cover(halo: R, q: R) -> f32 {
    let w = (halo.x + halo.w).min(q.x + q.w) - halo.x.max(q.x);
    let h = (halo.y + halo.h).min(q.y + q.h) - halo.y.max(q.y);
    (w.max(0.) * h.max(0.) / (q.w * q.h)).min(1.)
}
pub(super) fn tile(q: R) -> R {
    R::new(q.x + 8., q.y + 8., q.w - 16., q.h - 38.)
}
/// 卡片里放画面的地方。实时画面盖在最上层，要给编号和按钮让出一条
pub(super) fn screen(tile: R, live: bool) -> R {
    let (r, top) = (tile.inset(5.), if live { 25. } else { 0. });
    R::new(r.x, r.y + top, r.w, r.h - top)
}
/// 画面按原比例放进卡片；没有画面时占满
pub(super) fn picture(tile: R, pic: Option<&ID2D1Bitmap>, live: bool) -> R {
    let r = screen(tile, live);
    let Some(z) = pic.map(|b| unsafe { b.GetSize() }).filter(|z| z.width > 0. && z.height > 0.) else { return r };
    let k = (r.w / z.width).min(r.h / z.height);
    let (w, h) = (z.width * k, z.height * k);
    R::new(r.x + (r.w - w) / 2., r.y + (r.h - h) / 2., w, h)
}
fn center_icon(r: R) -> R {
    let n = 40_f32.min(r.h - 24.);
    R::new(r.x + (r.w - n) / 2., r.y + (r.h - n) / 2., n, n)
}
/// 抓不到画面的窗口：画一个示意的窗口轮廓，不留空白
fn sketch(g: &Gfx, r: R, a: f32) {
    let ink = |k: f32| C { a: k * a, ..g.fg() };
    g.fill(r, 8., ink(0.07));
    g.fill(R::new(r.x, r.y, r.w, 15.), 8., ink(0.10));
    for i in 0..3 {
        g.circle(r.x + 10. + i as f32 * 8., r.y + 7.5, 2., ink(0.28));
    }
    for (i, w) in [0.52, 0.68, 0.44].into_iter().enumerate() {
        g.fill(R::new(r.x + 10., r.y + 26. + i as f32 * 13., (r.w - 20.) * w, 5.), 2.5, ink(0.09));
    }
}
fn badge(g: &Gfx, icon: &ID2D1Bitmap, tile: R, op: f32) {
    let n = 32_f32.min(tile.h * 0.32);
    g.image(icon, R::new(tile.x + tile.w - n + 3., tile.y + tile.h - n + 3., n, n), op);
}

fn draw_shatter(g: &Gfx, d: &Departure, with_badge: bool) {
    let t = d.progress();
    let tile = tile(d.rect);
    let q = picture(tile, d.pic.as_ref(), d.live);
    // 底框和标题先退场，留下画面自己散开
    let fade = (1. - t / 0.45).clamp(0., 1.);
    if fade > 0. {
        let ink = |a: f32| C { a: a * fade, ..g.fg() };
        g.fill(tile, 11., ink(if g.lit() { 0.065 } else { 0.055 }));
        g.stroke(tile, 11., ink(if g.lit() { 0.12 } else { 0.06 }), 0.6);
        let caption = R::new(d.rect.x + 4., tile.y + tile.h + 2., d.rect.w - 8., 24.);
        g.text(&d.title, caption, 12., false, Al::C, ink(0.76));
    }
    let edge = d.shatter.intact(q.w, t);
    if edge < q.w {
        g.clip(Some(R::new(q.x + edge, q.y, q.w - edge, q.h)));
        match &d.pic {
            Some(b) => g.image_round(b, q, 8.),
            None => {
                sketch(g, q, 1.);
                if let Some(ic) = &d.icon {
                    g.image(ic, center_icon(q), 1.);
                }
            }
        }
        g.clip(None);
    }
    let cell = d.shatter.cell;
    let spot = center_icon(R::new(0., 0., q.w, q.h));
    let size = |b: &ID2D1Bitmap| unsafe { b.GetSize() };
    let (pic, icon) = (d.pic.as_ref().map(|b| (b, size(b))), d.icon.as_ref().map(|b| (b, size(b))));
    for (i, s) in d.shatter.shards.iter().enumerate() {
        if s.x >= edge - 0.01 {
            continue;
        }
        let Some((dx, dy, k, a)) = s.sample(t).filter(|v| v.3 > 0.04) else { continue };
        // 还没动的格子多画一点边，相邻格子之间不露缝
        let still = k >= 1.;
        let lap = if still { 0.6 } else { 0. };
        let (w, h) = ((cell + lap).min(q.w - s.x), (cell + lap).min(q.h - s.y));
        let (cx, cy) = (s.x + w / 2., s.y + h / 2.);
        // 圆角外的格子没有画面
        let (ox, oy) = ((8. - cx.min(q.w - cx)).max(0.), (8. - cy.min(q.h - cy)).max(0.));
        if ox * ox + oy * oy > 64. {
            continue;
        }
        let r = R::new(q.x + cx + dx - w * k / 2., q.y + cy + dy - h * k / 2., w * k, h * k);
        if let Some((b, z)) = pic {
            let (kx, ky) = (z.width / q.w, z.height / q.h);
            g.image_cut(b, r, R::new(s.x * kx, s.y * ky, w * kx, h * ky), a, still);
        } else if let Some((b, z)) = icon.filter(|_| spot.has(cx, cy)) {
            let (kx, ky) = (z.width / spot.w, z.height / spot.h);
            g.image_cut(b, r, R::new((s.x - spot.x) * kx, (s.y - spot.y) * ky, w * kx, h * ky), a, still);
        } else {
            g.fill(r, 0., C { a: 0.16 * a, ..g.fg() });
        }
        // 浅色窗口落在浅色面板上时，给飞起的碎片留一点暗边，否则看不清
        if i % 3 == 0 && k < 0.97 && !g.lit() && pic.is_some() {
            g.fill(r, 0., rgba(0, 0.16 * a));
        }
    }
    if let Some(ic) = d.icon.as_ref().filter(|_| with_badge && !d.live && d.pic.is_some()) {
        badge(g, ic, tile, (1. - (t - 0.35) / 0.35).clamp(0., 1.));
    }
}

fn draw_dust(g: &Gfx, s: &Session, with_badge: bool) {
    for d in &s.departures {
        let q = d.rect;
        if g.out(q, dust::REACH) {
            continue;
        }
        if d.grains.is_empty() {
            draw_shatter(g, d, with_badge);
            continue;
        }
        let age = d.progress() * dust::END;
        for grain in d.grains.iter() {
            let Some((x, y, size, a)) = grain.sample(age) else { continue };
            let radius = size / 2.;
            let corner = (13. - radius).max(0.);
            let cx = (13. - x.min(q.w - x)).max(0.);
            let cy = (13. - y.min(q.h - y)).max(0.);
            if cx * cx + cy * cy > corner * corner {
                continue;
            }
            if let Some(dots) = &s.dots {
                g.image(&dots[grain.bright as usize], R::new(q.x + x - radius, q.y + y - radius, size, size), a);
            } else {
                g.circle(q.x + x, q.y + y, radius * 0.6, rgba(0xdadce0, a * 0.5));
            }
        }
    }
}

fn magnify(r: R, factor: f32) -> R {
    R::new(r.x - r.w * factor / 2., r.y - r.h * factor / 2., r.w * (1. + factor), r.h * (1. + factor))
}

fn halo(g: &Gfx, r: R) {
    if g.out(r, 20.) {
        return;
    }
    let q = if crate::fade::on() { magnify(r, 0.032) } else { r };
    let edge = if g.lit() { rgba(0xffffff, 0.6) } else { C { a: 0.76, ..g.accent } };
    let glow = if g.lit() { rgba(0xffffff, 0.12) } else { C { a: 0.18, ..g.accent } };
    for i in 0..10 {
        let radius = i as f32 + 0.5;
        let opacity = (1. - radius / 11.).powi(2) * g.shadow;
        let mut shadow = q.inset(-radius);
        shadow.y += 3.;
        g.stroke(shadow, 15. + radius, rgba(0, opacity * if g.lit() { 0.27 } else { 0.09 }), 1.15);
        g.stroke(q.inset(-radius), 15. + radius, C { a: opacity * glow.a, ..glow }, 1.15);
    }
    if !g.selection_plate(q) {
        g.fill(q, 15., rgba(0xffffff, if g.lit() { 0.15 } else { 0.62 }));
        g.stroke(q, 15., edge, 1.8);
    }
}
fn fit(sw: f32, sh: f32, card: f32, max: usize, groups: bool, room: usize) -> Grid {
    let wide = (sw - 80.).min(1680.).max(220.);
    let tall = (sh - 80.).max(250.);
    let cols = (((wide - 42.) / card) as usize).clamp(1, max.max(1)).min(room.max(3));
    // 再窄也要放得下右上角的设置和更多按钮
    let width = (42. + card * cols as f32).clamp(324_f32.min(wide), wide);
    let cw = (width - 42.) / cols as f32;
    let dock = if groups && tall >= 300. { 60. } else { 0. };
    let ch = (128. * cw / 256.).clamp(96., 190.) + 52.;
    let available = tall - dock - 104.;
    // 多到放不下时最多四行，其余翻页。
    let rows = ((available / ch) as usize).clamp(1, 4).min(room.div_ceil(cols).max(1));
    let ch = ch.min(available);
    Grid { cols, rows, width, height: dock + 104. + ch * rows as f32, cw, ch, dock }
}

impl App {
    pub(super) fn switch_grid(&self) -> Grid {
        let room = match self.pop.as_ref().map(|p| &p.kind) {
            Some(Kind::Switcher(s)) => s.room,
            _ => 0,
        };
        self.switch_grid_for(room)
    }
    // 外框按打开时的窗口数收紧，窗口少时不留大片空白。
    fn switch_grid_for(&self, room: usize) -> Grid {
        let (l, t, r, b) = self.apps_bounds();
        fit(r - l, b - t, self.cfg.switch_width, self.cfg.switch_cols.round() as usize, self.cfg.switch_groups, room)
    }

    pub fn switch_draw(
        &self,
        g: &Gfx,
        p: &Popup,
        s: &Session,
        hits: &mut Vec<(R, Act)>,
        thumbs: &mut Vec<(isize, R, bool)>,
    ) -> (f32, f32, f32) {
        let grid = self.switch_grid_for(s.room);
        let view = self.switch_view();
        let (w, h) = (grid.width, grid.height);
        if g.dry.get() {
            return (w, h, 0.);
        }
        let m = &s.model;
        let (mx, my) = p.mouse;
        let center = M + w / 2.;
        let stage = R::new(M, M, w, h - grid.dock);
        let look = self.pop_look(&p.kind);
        let ink = |a| C { a, ..g.fg() };
        let light = C { a: 0.15, ..g.accent };
        let plate = |r: R, rad: f32| {
            self.cards.borrow_mut().push((r, rad));
            let old = g.finish.replace(0);
            g.plate(r, rad, look);
            g.finish.set(old);
        };
        self.cards.borrow_mut().clear();
        plate(stage, 26.);
        let sw = (w - 184.).clamp(100., 360.);
        let field = R::new(center - sw / 2., M + 16., sw, 34.);
        g.fill(field, 17., ink(if g.lit() { 0.09 } else { 0.055 }));
        g.stroke(
            field,
            17.,
            ink(match (g.lit(), m.query.is_empty()) {
                (true, true) => 0.16,
                (true, false) => 0.40,
                (false, true) => 0.10,
                (false, false) => 0.24,
            }),
            0.75,
        );
        g.glyph(0xE721, R::new(field.x + 6., field.y, 28., 34.), 13., g.fg2());
        let text = R::new(field.x + 36., field.y, sw - 68., 34.);
        let mut shown = m.query.as_str();
        if g.width(shown, 13., false) > text.w - 2. {
            let starts: Vec<_> = m.query.char_indices().map(|(i, _)| i).collect();
            let first = starts.partition_point(|&i| g.width(&m.query[i..], 13., false) > text.w - 2.);
            shown = starts.get(first).map_or("", |&i| &m.query[i..]);
        }
        if m.query.is_empty() {
            g.text(t!("switch.find"), text, 13., false, Al::L, g.fg2());
        } else {
            g.text(shown, text, 13., false, Al::L, g.fg());
        }
        let x = text.x + g.width(shown, 13., false).min(text.w);
        self.caret.set((x, text.y + 8.));
        if m.pinned {
            g.fill(R::new(x, text.y + 8., 1.5, 18.), 0., g.accent);
        }
        hits.push((field, Act::AppsFocus));
        if !m.query.is_empty() {
            let clear = R::new(field.x + sw - 31., field.y, 30., 34.);
            g.circle(clear.x + 15., clear.y + 17., 6.5, ink(if clear.has(mx, my) { 0.65 } else { 0.4 }));
            g.glyph(0xE711, clear, 7., rgba(if g.lit() { 0 } else { 0xffffff }, 0.95));
            hits.push((clear, Act::AppsClear));
        }
        if w >= 290. {
            for (x, glyph, a) in
                [(w - 82., 0xE713, Act::Goto(crate::settings::SWITCHER)), (w - 48., 0xE712, Act::SwitchMore)]
            {
                let q = R::new(M + x, M + 19., 28., 28.);
                g.fill(q, 14., ink(if q.has(mx, my) { 0.14 } else { 0.06 }));
                g.stroke(q, 14., ink(0.10), 0.75);
                g.glyph(glyph, q, 13., g.fg());
                hits.push((q, a));
            }
        }
        if w >= 740. {
            let key_w = if m.pinned { 25. } else { 55. };
            let key = R::new(M + w - 130. - key_w, M + 23., key_w, 20.);
            g.fill(key, 6., g.card());
            g.text(if m.pinned { "↩" } else { "Alt+Tab" }, key, 11., true, Al::C, g.fg());
            g.text(t!("switch.go"), R::new(key.x + key.w + 4., key.y, 42., 20.), 11., false, Al::L, g.fg2());
        }
        let nums = self.cfg.switch_nums;
        let start = m.index / grid.size() * grid.size();
        let page = &m.visible[start..(start + grid.size()).min(m.visible.len())];
        let icon = |c: &Card, q: R| {
            if let Some(ic) = self.icons.get(&c.key, &c.exe, c.hwnd, 64) {
                g.image(&ic, q, 1.);
            } else {
                g.glyph(0xE8A5, q, q.h * 0.68, g.fg2());
            }
        };
        if let Some(c) = m.filter.as_ref().and_then(|key| m.cards.iter().find(|c| &c.key == key)) {
            let room = field.x - M - 30.;
            if room >= 60. {
                let chip = R::new(M + 20., M + 19., room.min(g.width(&c.app, 11.5, false) + 58.), 28.);
                g.fill(chip, 14., if chip.has(mx, my) { ink(0.14) } else { light });
                icon(c, R::new(chip.x + 8., chip.y + 6., 16., 16.));
                g.text(&c.app, R::new(chip.x + 29., chip.y, chip.w - 53., chip.h), 11.5, false, Al::L, g.fg());
                g.glyph(0xE711, R::new(chip.x + chip.w - 23., chip.y, 20., chip.h), 9., g.fg2());
                hits.push((chip, Act::App(String::new())));
            }
        }
        let mut ring = None;
        if page.is_empty() && s.departures.is_empty() {
            g.text(t!("switch.empty"), stage, 15., false, Al::C, g.fg2());
        } else if let Some(c) = m.selected().filter(|c| !s.closing(c)) {
            let r = s.motion.as_ref().map_or_else(|| grid.card_rect(s, m.index - start, c.hwnd), Glide::rect);
            halo(g, r);
            ring = Some(r);
        }
        for (i, &idx) in page.iter().enumerate() {
            let c = &m.cards[idx];
            if s.closing(c) {
                continue;
            }
            let slot = grid.card_rect(s, i, c.hwnd);
            let lit = ring.map_or(0., |r| cover(r, slot));
            // 选框到了才加粗标题、露出按钮，不抢在前面
            let (active, hover) = (start + i == m.index && lit >= 0.5, slot.has(mx, my));
            hits.push((slot, Act::Activate(c.hwnd)));
            let q = if crate::fade::on() {
                // 跟着选框一起放大缩小，不等选框到了再跳
                magnify(slot, (0.032 * lit).max(if hover { 0.012 } else { 0. }))
            } else {
                slot
            };
            let tile = tile(q);
            let shot = if view == 0 || view == 1 && s.under { s.pic(g, c.hwnd) } else { None };
            let sliding = s.shifts.iter().any(|(h, _)| *h == c.hwnd);
            // 还没抓到画面时先由系统缩略图顶上，画面到了再换
            let live = match view {
                // 滑动时藏起来，由画在卡片里的画面代替，免得和卡片错开一帧
                1 => !(sliding && s.veil && shot.is_some()),
                0 => shot.is_none() && !c.minimized && !sliding,
                _ => false,
            };
            if live {
                thumbs.push((c.hwnd, screen(tile, view == 1), c.minimized));
            }
            if !hover && !active && g.out(q, 2.) {
                continue;
            }
            if hover && !active {
                g.fill(q, 15., rgba(0xffffff, if g.lit() { 0.08 } else { 0.42 }));
                g.stroke(q.inset(0.4), 15., ink(if g.lit() { 0.20 } else { 0.10 }), 0.8);
            }
            g.fill(tile, 11., ink(if g.lit() { 0.065 } else { 0.055 }));
            let opacity = if active {
                0.14
            } else if hover {
                0.10
            } else {
                0.06
            };
            g.stroke(tile, 11., ink(if g.lit() { opacity * 2. } else { opacity }), if active { 1. } else { 0.6 });
            if view == 2 {
                let sz = (40. * q.w / slot.w).min(tile.h - 24.);
                let mid = tile.x + tile.w / 2.;
                let iy = tile.y + (tile.h - sz - 24.) / 2.;
                icon(c, R::new(mid - sz / 2., iy, sz, sz));
                g.text(&c.app, R::new(tile.x + 6., iy + sz + 7., tile.w - 12., 17.), 11.5, false, Al::C, ink(0.70));
            } else {
                let r = picture(tile, shot.as_ref(), view == 1);
                if let Some(b) = &shot {
                    g.image_round(b, r, 8.);
                    g.stroke(r.inset(0.4), 8., ink(if g.lit() { 0.16 } else { 0.10 }), 0.8);
                    if self.cfg.switch_badge && view == 0 {
                        if let Some(ic) = self.icons.get(&c.key, &c.exe, c.hwnd, 64) {
                            badge(g, &ic, tile, 1.);
                        }
                    }
                } else {
                    // 实时画面会盖在上面，窗口比例不同时不在两侧露出示意图
                    if view != 1 || c.minimized {
                        sketch(g, r, 1.);
                    }
                    icon(c, center_icon(r));
                }
            }
            let mut caption = R::new(q.x + 4., tile.y + tile.h + 2., q.w - 8., 24.);
            let size = if active { 12.5 } else { 12. };
            // 系统画的实时画面总在最上层，盖得住角标，图标改放到标题前面
            if view == 1 && self.cfg.switch_badge {
                let text = g.width(m.caption(idx), size, active).min(caption.w - 22.);
                let x = caption.x + (caption.w - text - 22.) / 2.;
                icon(c, R::new(x, caption.y + 4., 16., 16.));
                caption = R::new(x + 22., caption.y, text + 2., caption.h);
            }
            g.text(
                m.caption(idx),
                caption,
                size,
                active,
                Al::C,
                ink(if active { 0.96 } else { 0.76 }),
            );
            if nums && start + i < 9 {
                let badge = R::new(tile.x + tile.w - 31., tile.y + 7., 24., 18.);
                g.fill(badge, 9., if g.lit() { rgba(0, 0.45) } else { rgba(0xffffff, 0.84) });
                g.text(&(start + i + 1).to_string(), badge, 10.5, true, Al::C, g.fg());
            }
            if c.minimized {
                let badge = R::new(tile.x + tile.w - if nums && start + i < 9 { 57. } else { 29. }, tile.y + 7., 22., 18.);
                g.fill(badge, 9., rgba(0, 0.55));
                g.glyph(0xE738, badge, 10., rgba(0xffffff, 1.));
            }
            if active || hover {
                for (j, (act, col, glyph)) in
                    [(Act::CloseWin(c.hwnd), 0xFF6059, 0xE711), (Act::Min(c.hwnd), 0xFFBD44, 0xE738)]
                        .into_iter()
                        .enumerate()
                {
                    if j == 1 && c.minimized {
                        continue;
                    }
                    let btn = R::new(tile.x - 6. + j as f32 * 25., tile.y - 8., 24., 24.);
                    g.circle(btn.x + 12., btn.y + 13., 10., rgba(0, 0.09));
                    g.circle(btn.x + 12., btn.y + 12., if btn.has(mx, my) { 10.5 } else { 9.5 }, rgba(col, 1.));
                    g.glyph(glyph, btn, 9., if j == 0 { rgba(0xffffff, 1.) } else { rgba(0, 0.7) });
                    hits.push((btn, act));
                }
            }
        }
        for d in s.departures.iter().filter(|d| d.live && d.fresh > 1) {
            thumbs.push((d.id.0, screen(tile(d.rect), true), false));
        }
        draw_dust(g, s, self.cfg.switch_badge);
        let footer = R::new(M + 21., M + stage.h - 34., w - 42., 24.);
        let count = t!("switch.count", m.visible.len());
        let pages = m.visible.len().div_ceil(grid.size());
        let label = if pages > 1 { format!("{count}   ·   {} / {pages}", 1 + start / grid.size()) } else { count };
        g.glyph(0xE7C4, R::new(footer.x, footer.y, 14., 24.), 11., g.fg2());
        g.text(&label, R::new(footer.x + 19., footer.y, footer.w - 19., 24.), 11., false, Al::L, g.fg2());
        if w > 470. && self.cfg.switch_tips {
            g.text(t!("switch.hint"), footer, 11., false, Al::R, g.fg2());
        }
        if grid.dock > 0. {
            let room = ((w.min(720.) - 76.) / 40.) as usize;
            let overflow = m.groups.len() > room;
            let n = if overflow { room.saturating_sub(2).max(1) } else { m.groups.len() };
            let offset = s.group_start.min(m.groups.len().saturating_sub(n));
            let width = 76. + 40. * n as f32 + if overflow { 60. } else { 0. };
            let pill = R::new(center - width / 2., M + h - 50., width, 50.);
            plate(pill, 25.);
            let left = pill.x + 12. + if overflow { 30. } else { 0. };
            let y = pill.y + 8.;
            if overflow {
                for (x, glyph, target) in [
                    (pill.x + 5., 0xE76B, offset.saturating_sub(n)),
                    (pill.x + width - 35., 0xE76C, (offset + n).min(m.groups.len() - n)),
                ] {
                    let q = R::new(x, y, 30., 34.);
                    g.glyph(glyph, q, 12., if target != offset { g.fg() } else { g.fg2() });
                    hits.push((q, Act::Tab(target)));
                }
            }
            g.fill(R::new(left + 42., y + 6., 1., 22.), 0.5, ink(0.16));
            for i in 0..=n {
                let q = R::new(left + i as f32 * 40. + if i > 0 { 12. } else { 0. }, y, 34., 34.);
                let c = i.checked_sub(1).map(|j| &m.cards[m.groups[offset + j]]);
                let current = m.filter.as_ref() == c.map(|c| &c.key);
                if current || q.has(mx, my) {
                    g.fill(q, 9., if current { light } else { ink(0.07) });
                }
                if current {
                    g.stroke(q.inset(0.5), 9., C { a: 0.60, ..g.accent }, 1.);
                    g.circle(q.x + 17., q.y + 38., 2., g.accent);
                }
                if let Some(c) = c {
                    if !g.out(q, 2.) {
                        icon(c, q.inset(if q.has(mx, my) { 1. } else { 3. }));
                    }
                    let total = m.counts[offset + i - 1];
                    if total > 1 {
                        let badge = R::new(q.x + 22., q.y - 3., 17., 14.);
                        g.fill(badge, 7., g.accent);
                        g.text(&total.to_string(), badge, 9., true, Al::C, rgba(0xffffff, 1.));
                    }
                } else {
                    for x in [10.5, 17.5] {
                        for y in [10.5, 17.5] {
                            g.fill(R::new(q.x + x, q.y + y, 6., 6.), 1.35, if current { g.accent } else { ink(0.7) });
                        }
                    }
                }
                hits.push((q, Act::App(c.map(|c| c.key.clone()).unwrap_or_default())));
            }
        }
        (w, h, 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glide_reaches_any_card_smoothly() {
        let g = fit(1920., 1000., 256., 5, true, 10);
        for hz in [60., 144., 240.] {
            // 从第一行末尾到第二行开头，中途又改去末尾
            let mut m = Glide::new(g.slot(4), g.slot(5));
            let (mut last, mut far) = (m.rect(), 0_f32);
            for i in 0..(hz * 0.6) as usize {
                if i == (hz * 0.05) as usize {
                    m.to = g.slot(9);
                }
                m.go(1. / hz);
                let r = m.rect();
                far = far.max((r.x - last.x).hypot(r.y - last.y));
                last = r;
            }
            assert_eq!((last.x, last.y), (g.slot(9).x, g.slot(9).y));
            assert!(far < 14_000. / hz, "{hz}Hz 单帧跳了 {far}");
        }
        assert_eq!((cover(g.slot(1), g.slot(1)), cover(g.slot(1), g.slot(2))), (1., 0.));
        let (t, s) = (g.touched(g.slot(1)), g.slot(1).inset(-22.));
        assert_eq!((t.x, t.y, t.w, t.h), (s.x, s.y, s.w, s.h));
    }
    #[test]
    fn panel_hugs_its_windows() {
        let two = fit(1920., 1000., 256., 5, true, 2);
        let ten = fit(1920., 1000., 256., 5, true, 10);
        assert_eq!((two.cols, two.rows, ten.cols, ten.rows), (3, 1, 5, 2));
        assert!(two.width < ten.width && two.height < ten.height);
        for (w, h) in [(400., 700.), (800., 560.), (1280., 680.), (1920., 1000.), (3840., 2100.)] {
            for card in [180., 256., 360.] {
                for room in [0, 1, 5, 9, 60] {
                    let g = fit(w, h, card, 8, true, room);
                    assert!(g.width <= w && g.height <= h && g.cols * g.rows >= 1);
                    assert!(g.width >= 324_f32.min(w - 80.));
                    let last = g.slot(g.size() - 1);
                    assert!(last.x + last.w <= M + g.width && last.y + last.h <= M + g.height - g.dock - 30.);
                }
            }
        }
    }
}
