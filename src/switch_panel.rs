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
    fn slot(&self, i: usize) -> R {
        R::new(
            M + 28. + (i % self.cols) as f32 * self.cw,
            M + 72. + (i / self.cols) as f32 * self.ch,
            self.cw - 14.,
            self.ch - 14.,
        )
    }
}

fn draw_dust(g: &Gfx, s: &Session) {
    for d in &s.departures {
        let q = d.rect;
        if g.out(q, 1.) {
            continue;
        }
        let age = d.start.elapsed().as_secs_f32();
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

fn halo(g: &Gfx, r: R) {
    if g.out(r, 16.) {
        return;
    }
    let q = if crate::fade::on() { R::new(r.x - r.w * 0.016, r.y - r.h * 0.016, r.w * 1.032, r.h * 1.032) } else { r };
    let edge = if g.lit() { rgba(0xffffff, 0.6) } else { C { a: 0.76, ..g.accent } };
    for i in 1..=6 {
        let f = i as f32;
        g.stroke(q.inset(-f), 15. + f, C { a: 0.028 * (7. - f), ..if g.lit() { rgba(0, 1.) } else { edge } }, 1.1);
    }
    if !g.selection_plate(q) {
        g.fill(q, 15., rgba(0xffffff, if g.lit() { 0.15 } else { 0.62 }));
        g.stroke(q, 15., edge, 1.8);
    }
}
impl App {
    pub(super) fn switch_grid(&self) -> Grid {
        let (l, t, r, b) = self.apps_bounds();
        let width = (r - l - 100.).clamp(324., 1124.).min((r - l - 16.).max(220.));
        let height = (b - t - 100.).clamp(250., 644.);
        let dock = if self.cfg.switch_groups && height >= 300. { 60. } else { 0. };
        let cols = (((width - 42.) / (self.cfg.switch_width * 0.88)).floor() as usize)
            .clamp(1, self.cfg.switch_cols.round() as usize);
        let cw = (width - 42.) / cols as f32;
        let ch = if self.cfg.switch_live { (124. * self.cfg.switch_width / 256.).clamp(102., 156.) } else { 88. } + 52.;
        let available = height - dock - 100.;
        let rows = ((available / ch).floor() as usize).max(1);
        Grid { cols, rows, width, height, cw, ch: ch.min(available), dock }
    }

    pub fn switch_draw(
        &self,
        g: &Gfx,
        p: &Popup,
        s: &Session,
        hits: &mut Vec<(R, Act)>,
        thumbs: &mut Vec<(isize, R, bool)>,
    ) -> (f32, f32, f32) {
        let grid = self.switch_grid();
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
        let sw = (w - 180.).clamp(100., 360.);
        let field = R::new(center - sw / 2., M + 16., sw, 34.);
        g.fill(field, 17., ink(0.065));
        g.stroke(field, 17., if m.pinned { C { a: 0.72, ..g.accent } } else { ink(0.15) }, 1.);
        g.glyph(0xE721, R::new(field.x + 6., field.y, 28., 34.), 13., g.fg2());
        let text = R::new(field.x + 36., field.y, sw - 68., 34.);
        let mut shown = m.query.as_str();
        while !shown.is_empty() && g.width(shown, 13., false) > text.w - 2. {
            shown = &shown[shown.chars().next().unwrap().len_utf8()..];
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
            g.glyph(0xE711, clear, 11., g.fg2());
            hits.push((clear, Act::AppsClear));
        }
        if w >= 290. {
            for (x, glyph, a) in [(w - 82., 0xE713, Act::Goto(12)), (w - 48., 0xE72C, Act::Reload)] {
                let q = R::new(M + x, M + 19., 28., 28.);
                g.fill(q, 14., ink(if q.has(mx, my) { 0.14 } else { 0.06 }));
                g.stroke(q, 14., ink(0.10), 0.75);
                g.glyph(glyph, q, 13., g.fg());
                hits.push((q, a));
            }
        }
        if w >= 740. {
            let key = R::new(M + w - 150., M + 23., 25., 20.);
            g.fill(key, 6., g.card());
            g.text("↩", key, 12., true, Al::C, g.fg());
            g.text(t!("switch.go"), R::new(key.x + 29., key.y, 40., 20.), 11.5, false, Al::L, g.fg2());
        }
        let start = m.index / grid.size() * grid.size();
        let page = &m.visible[start..(start + grid.size()).min(m.visible.len())];
        let icon = |c: &Card, q: R| {
            if let Some(ic) = self.icons.get(&c.key, &c.exe, c.hwnd, 64) {
                g.image(&ic, q, 1.);
            } else {
                g.glyph(0xE8A5, q, q.h * 0.68, g.fg2());
            }
        };
        if page.is_empty() && s.departures.is_empty() {
            g.text(t!("switch.empty"), stage, 15., false, Al::C, g.fg2());
        } else if let Some(c) = m.selected().filter(|c| !s.closing(c)) {
            halo(g, s.motion.as_ref().map_or_else(|| grid.card_rect(s, m.index - start, c.hwnd), Motion::rect));
        }
        for (i, &idx) in page.iter().enumerate() {
            let c = &m.cards[idx];
            if s.closing(c) {
                continue;
            }
            let q = grid.card_rect(s, i, c.hwnd);
            let (active, hover) = (start + i == m.index, q.has(mx, my));
            hits.push((q, Act::Activate(c.hwnd)));
            let tile = R::new(q.x + 8., q.y + 8., q.w - 16., q.h - 38.);
            if self.cfg.switch_live {
                thumbs.push((c.hwnd, R::new(tile.x + 4., tile.y + 30., tile.w - 8., tile.h - 34.), c.minimized));
            }
            if !hover && !active && g.out(q, 2.) {
                continue;
            }
            if hover && !active {
                g.fill(q, 15., rgba(0xffffff, if g.lit() { 0.08 } else { 0.42 }));
                g.stroke(q.inset(0.4), 15., ink(if g.lit() { 0.20 } else { 0.10 }), 0.8);
            }
            g.fill(tile, 11., ink(if g.lit() { 0.07 } else { 0.055 }));
            g.stroke(tile, 11., ink(if active { 0.15 } else { 0.06 }), 0.85);
            let sz = (if self.cfg.switch_live { 38.0_f32 } else { 40. }).min(tile.h - 24.);
            let mid = tile.x + tile.w / 2.;
            let iy = tile.y + (tile.h - sz - 24.) / 2.;
            icon(c, R::new(mid - sz / 2., iy, sz, sz));
            g.text(&c.app, R::new(tile.x + 6., iy + sz + 7., tile.w - 12., 17.), 11.5, false, Al::C, ink(0.70));
            let caption = R::new(q.x + 4., tile.y + tile.h + 2., q.w - 8., 24.);
            g.text(&c.title, caption, 11.5, active, Al::C, ink(if active { 0.96 } else { 0.76 }));
            if start + i < 9 {
                let badge = R::new(tile.x + tile.w - 31., tile.y + 7., 24., 18.);
                g.fill(badge, 9., if g.lit() { rgba(0, 0.45) } else { rgba(0xffffff, 0.84) });
                g.text(&(i + 1).to_string(), badge, 10.5, true, Al::C, g.fg());
            }
            if c.minimized {
                let badge = R::new(tile.x + tile.w - if start + i < 9 { 57. } else { 29. }, tile.y + 7., 22., 18.);
                g.fill(badge, 9., rgba(0, 0.55));
                g.glyph(0xE738, badge, 10., rgba(0xffffff, 1.));
            }
            if active || hover {
                for (j, (act, col, glyph)) in
                    [(Act::CloseWin(c.hwnd), 0xFF6059, 0xE711), (Act::Min(c.hwnd), 0xFFBD44, 0xE738)].into_iter().enumerate()
                {
                    if j == 1 && c.minimized {
                        continue;
                    }
                    let btn = R::new(tile.x + 5. + j as f32 * 28., tile.y + 4., 24., 24.);
                    g.circle(btn.x + 12., btn.y + 13., 10., rgba(0, 0.09));
                    g.circle(btn.x + 12., btn.y + 12., if btn.has(mx, my) { 10.5 } else { 9.5 }, rgba(col, 1.));
                    g.glyph(glyph, btn, 9., if j == 0 { rgba(0xffffff, 1.) } else { rgba(0, 0.7) });
                    hits.push((btn, act));
                }
            }
        }
        draw_dust(g, s);
        let footer = R::new(M + 21., M + stage.h - 34., w - 42., 24.);
        let count = t!("switch.count", m.visible.len());
        let pages = m.visible.len().div_ceil(grid.size());
        let label = if pages > 1 { format!("{count}   ·   {} / {pages}", 1 + start / grid.size()) } else { count };
        g.glyph(0xE7C4, R::new(footer.x, footer.y, 14., 24.), 11., g.fg2());
        g.text(&label, R::new(footer.x + 19., footer.y, footer.w - 19., 24.), 11., false, Al::L, g.fg2());
        if w > 470. {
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
                    g.circle(q.x + 17., q.y + 38., 2., g.accent);
                }
                if let Some(c) = c {
                    if !g.out(q, 2.) {
                        icon(c, q.inset(if q.has(mx, my) { 0. } else { 3. }));
                    }
                    let total = m.counts[offset + i - 1];
                    if total > 1 {
                        let badge = R::new(q.x + 22., q.y - 3., 17., 14.);
                        g.fill(badge, 7., g.accent);
                        g.text(&total.to_string(), badge, 9., true, Al::C, rgba(0xffffff, 1.));
                    }
                } else {
                    g.glyph(0xE80A, q, 17., g.accent);
                }
                hits.push((q, Act::App(c.map(|c| c.key.clone()).unwrap_or_default())));
            }
        }
        (w, h, 0.)
    }
}
