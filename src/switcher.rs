//! Alt+Tab。钩子只投递命令；窗口清单、搜索、DWM 和焦点全部在 UI 线程处理。
#[path = "switch_dust.rs"]
mod dust;
use std::{sync::Arc, time::Instant};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
#[path = "switch_model.rs"]
mod model;
#[path = "switch_panel.rs"]
mod panel;
use self::model::{Card, Model};
use crate::app::App;
use crate::popup::{Act, At, Kind, Popup};
use crate::{config::Config, gfx::R, taskbar, tasks};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MESSAGE: u32 = WM_APP + 78;
pub const T_SHOW: usize = 45;
const FIRST: u16 = 0x8000;
const RELEASE: u16 = 0;
const SHOT: u16 = 0x300;
const NEXT: u16 = 0x100;
const PREV: u16 = 0x101;
const SAME: u16 = 0x102;
const SAME_BACK: u16 = 0x103;
pub const ALT_NUMBER: u16 = 0x200;
static READY: AtomicBool = AtomicBool::new(false);
pub fn inventory(ready: bool) {
    READY.store(ready, SeqCst);
}
static ENABLED: AtomicBool = AtomicBool::new(false);
/// Alt+` 和 Alt+Shift+` 各自是否接管
static APP_KEYS: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
static SKIP_FULL: AtomicBool = AtomicBool::new(false);
static FULL: AtomicBool = AtomicBool::new(false);
static PANEL: AtomicIsize = AtomicIsize::new(0);
static SERIAL: AtomicUsize = AtomicUsize::new(1);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// [Alt+`, Alt+Shift+`]；用户自己设成了别的快捷键的那个让给它
fn same_keys(cfg: &Config) -> [bool; 2] {
    [1, 5].map(|m| cfg.switch_same && !cfg.hotkeys.iter().any(|h| crate::sys::parse_hotkey(&h.keys) == Some((m, VK_OEM_3.0 as u32))))
}
pub fn configure(cfg: &Config, shot: bool) {
    for (on, v) in APP_KEYS.iter().zip(same_keys(cfg)) {
        on.store(v, SeqCst);
    }
    SKIP_FULL.store(cfg.switch_full, SeqCst);
    ENABLED.store(cfg.switcher && !shot, SeqCst);
    if !enabled() {
        ACTIVE.store(0, SeqCst);
    }
}
pub fn enabled() -> bool {
    ENABLED.load(SeqCst)
}
pub fn fullscreen(full: bool) {
    FULL.store(full, SeqCst);
}
pub fn showing() -> bool {
    PANEL.load(SeqCst) != 0
}
/// 后台抓到了新画面。面板开着才通知，由 UI 线程只重画那一张卡片
pub fn shot_ready(h: isize) {
    if let Some(&ui) = crate::APP_CTL.get().filter(|_| showing()) {
        unsafe { let _ = PostMessageW(Some(HWND(ui as _)), MESSAGE, WPARAM(h as usize), LPARAM(SHOT as isize)); }
    }
}
pub fn owns(hwnd: isize) -> bool {
    hwnd != 0 && PANEL.load(SeqCst) == hwnd
}
// 最近一次钩子见到 Alt+Tab 的时刻和当时的状态，只用来写日志。
static SEEN: AtomicUsize = AtomicUsize::new(0);
static SEEN_STATE: AtomicUsize = AtomicUsize::new(0);
fn tick() -> usize {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() as usize }
}
/// 接管开着却弹出了系统切换器，说明这次按键没被拦住：记下原因并重装钩子
pub fn watch_native(h: HWND) {
    if !enabled() || !matches!(tasks::class_of(h).as_str(), "MultitaskingViewFrame" | "XamlExplorerHostIslandWindow" | "TaskSwitcherWnd") {
        return;
    }
    let (seen, state) = (SEEN.load(SeqCst), SEEN_STATE.load(SeqCst));
    let ago = if seen == 0 { "从未收到".into() } else { format!("{} ms 前", tick().saturating_sub(seen)) };
    crate::config::log(&format!(
        "系统切换器弹出，重装键盘钩子。上次收到 Tab：{ago}，标志={:#x} Ctrl={} Win={} 会话={} 清单={} 全屏={}",
        state & 0xff, state >> 8 & 1, state >> 9 & 1, state >> 10 & 1, READY.load(SeqCst), FULL.load(SeqCst)
    ));
    crate::winkey::renew();
}
fn end(id: usize) {
    let _ = ACTIVE.compare_exchange(id, 0, SeqCst, SeqCst);
}
pub fn dismiss(id: usize, hwnd: HWND) {
    end(id);
    let _ = PANEL.compare_exchange(hwnd.0 as isize, 0, SeqCst, SeqCst);
}

/// 按住不放时每一步至少隔这么久，让选框停稳再走下一格
const STEP: usize = 240;
#[derive(Clone, Copy, Default)]
struct Pace {
    vk: u16,
    down: usize,
    step: usize,
}
impl Pace {
    /// 这次按下要不要走一步。远程控制会把长按拆成很密的一按一松，间隔短到手按不出来的也算长按
    fn step(&mut self, vk: u16, held: bool, now: usize) -> bool {
        let same = self.vk == vk;
        let held = same && (held || now.wrapping_sub(self.down) < 60);
        (self.vk, self.down) = (vk, now);
        if held && now.wrapping_sub(self.step) < STEP {
            return false;
        }
        self.step = now;
        true
    }
}
thread_local! { static PACE: std::cell::Cell<Pace> = const { std::cell::Cell::new(Pace { vk: 0, down: 0, step: 0 }) }; }

// 配对吞掉已接管键的抬起，即使 Alt 先松开。绝不吞 Alt 自身的抬起。
thread_local! { static EAT: std::cell::Cell<[u64;4]> = const { std::cell::Cell::new([0;4]) }; }
pub unsafe fn keyboard(ui: isize, k: &KBDLLHOOKSTRUCT, vk: VIRTUAL_KEY, down: bool) -> bool {
    // 远程桌面也会标记 LLKHF_INJECTED。自身补发的按键已由 winkey 的 MARK 过滤，
    // 这里仅排除低完整性来源，按下和松开采用同一规则。
    let on = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
    if down && vk == VK_TAB {
        let state = k.flags.0 as usize & 0xff
            | (on(VK_CONTROL) as usize) << 8
            | ((on(VK_LWIN) || on(VK_RWIN)) as usize) << 9
            | ((ACTIVE.load(SeqCst) != 0) as usize) << 10;
        SEEN_STATE.store(state, SeqCst);
        SEEN.store(tick(), SeqCst);
    }
    if !enabled() || k.flags.contains(LLKHF_LOWER_IL_INJECTED) || vk.0 > 255 {
        return false;
    }
    let post = |id, key: u16| PostMessageW(Some(HWND(ui as _)), MESSAGE, WPARAM(id), LPARAM(key as isize)).is_ok();
    let mut id = ACTIVE.load(SeqCst);
    let slot = vk.0 as usize / 64;
    let bit = 1u64 << (vk.0 % 64);
    if !down {
        if id != 0 && matches!(vk, VK_LMENU | VK_RMENU | VK_MENU) {
            let other = if vk == VK_LMENU { VK_RMENU } else { VK_LMENU };
            if !on(other) {
                end(id);
                post(id, RELEASE);
            }
        }
        let mut keys = EAT.get();
        if keys[slot] & bit == 0 {
            return false;
        }
        keys[slot] &= !bit;
        EAT.set(keys);
        return true;
    }
    if !k.flags.contains(LLKHF_ALTDOWN) || on(VK_LWIN) || on(VK_RWIN) {
        return false;
    }
    if id == 0 && (!READY.load(SeqCst) || !matches!(vk, VK_TAB | VK_OEM_3)) {
        return false;
    }
    let mut key = if id != 0
        && (matches!(vk, VK_ESCAPE | VK_RETURN | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_BACK)
            || (49..=57).contains(&vk.0))
    {
        if (49..=57).contains(&vk.0) {
            ALT_NUMBER | vk.0
        } else {
            vk.0
        }
    } else if on(VK_CONTROL) || (id == 0 && SKIP_FULL.load(SeqCst) && FULL.load(SeqCst)) {
        return false;
    } else if vk == VK_TAB {
        if on(VK_SHIFT) {
            PREV
        } else {
            NEXT
        }
    } else if vk == VK_OEM_3 && APP_KEYS[on(VK_SHIFT) as usize].load(SeqCst) {
        if on(VK_SHIFT) {
            SAME_BACK
        } else {
            SAME
        }
    } else {
        // WM_SYSCHAR 从键盘队列翻译，松键通知可能先到。先锁定搜索，字符本身仍由系统处理。
        if id != 0 && owns(foreground()) && matches!(vk.0, 0x20 | 0x30..=0x5a | 0x60..=0x6f | 0xba..=0xe2) {
            post(id, VK_PROCESSKEY.0);
        }
        return false;
    };
    if matches!(vk, VK_TAB | VK_OEM_3 | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
        let mut pace = PACE.get();
        let go = pace.step(vk.0, EAT.get()[slot] & bit != 0, tick());
        PACE.set(pace);
        if !go && id != 0 {
            let mut keys = EAT.get();
            keys[slot] |= bit;
            EAT.set(keys);
            return true;
        }
    }
    if id == 0 {
        key |= FIRST;
        id = SERIAL.fetch_add(1, SeqCst);
        ACTIVE.store(id, SeqCst);
    }
    if !post(id, key) {
        end(id);
        return false;
    }
    let mut keys = EAT.get();
    keys[slot] |= bit;
    EAT.set(keys);
    true
}

pub struct Pending {
    id: usize,
    origin: isize,
    same: bool,
    back: bool,
    target: (isize, u32),
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub id: usize,
    pub model: Model,
    pub layout: Vec<(isize, R, bool)>,
    pub scale: f32,
    pub dirty: Option<R>,
    pub motion: Option<Glide>,
    pub pressed: Option<usize>,
    pub group_start: usize,
    high: Option<u16>,
    departures: Vec<Departure>,
    dots: Option<[ID2D1Bitmap; 2]>,
    shifts: Vec<(isize, Motion)>,
    /// 实时画面底下也垫一张抓好的画面，补位滑动时用
    under: bool,
    /// 滑动中的实时画面已经藏好，可以开始移动
    veil: bool,
    /// 滑完后再垫几帧，等实时画面盖回来
    settle: u8,
    /// 刚最小化、列表里又没有别的可选的窗口。松开 Alt 时不把它还原
    tucked: isize,
    /// 决定面板大小的窗口数。只增不减，关闭和筛选时外框不跳
    room: usize,
    /// 卡片画面。None 表示还没抓到，收到通知后再取
    pics: std::cell::RefCell<std::collections::HashMap<isize, Option<ID2D1Bitmap>>>,
}
#[derive(Clone, Debug)]
struct Departure {
    id: (isize, u32),
    rect: R,
    start: Instant,
    secs: f32,
    title: String,
    pic: Option<ID2D1Bitmap>,
    icon: Option<ID2D1Bitmap>,
    live: bool,
    /// 起头几帧：先垫好碎裂画面，再撤实时画面，到 0 才请窗口关闭，不露出它退出时的白屏
    fresh: u8,
    asked: bool,
    grains: Arc<[dust::Grain]>,
    shatter: Arc<dust::Shatter>,
}
impl Departure {
    fn progress(&self) -> f32 {
        self.start.elapsed().as_secs_f32() / self.secs
    }
}
impl Session {
    pub fn animating(&self) -> bool {
        self.motion.is_some() || !self.departures.is_empty() || !self.shifts.is_empty() || self.under
    }
    /// 补位动画从现在重新计时
    fn hold_shifts(&mut self) {
        let now = Instant::now();
        self.shifts.iter_mut().for_each(|(_, m)| m.start = now);
    }
    /// 请该关的窗口关闭，all 为真时不再等画面
    pub(crate) fn ask_close(&mut self, all: bool) -> bool {
        let mut any = false;
        for d in self.departures.iter_mut().filter(|d| !d.asked && (all || d.fresh == 0)) {
            d.asked = true;
            any = true;
            tasks::close(d.id.0);
        }
        any
    }
    fn closing(&self, c: &Card) -> bool {
        self.departures.iter().any(|d| d.id == (c.hwnd, c.pid))
    }
    fn skip_closing(&mut self, delta: isize) {
        for _ in 0..self.model.visible.len() {
            if !self.model.selected().is_some_and(|c| self.closing(c)) {
                break;
            }
            self.model.step(delta);
        }
    }
    pub(super) fn include(&mut self, r: R) {
        self.dirty = Some(self.dirty.map_or(r, |a| {
            let (x, y) = (r.x.min(a.x), r.y.min(a.y));
            R::new(x, y, (r.x + r.w).max(a.x + a.w) - x, (r.y + r.h).max(a.y + a.h) - y)
        }));
    }
    fn pic(&self, g: &crate::gfx::Gfx, h: isize) -> Option<ID2D1Bitmap> {
        self.pics
            .borrow_mut()
            .entry(h)
            .or_insert_with(|| tasks::shot(h, |w, h, px| g.bitmap_wh(w, h, px)).flatten())
            .clone()
    }
    fn depart(&mut self, a: &Leave, id: (isize, u32), rect: R) {
        if self.departures.len() >= dust::LIMIT || a.fx > 1 || !crate::fade::on() {
            return;
        }
        let Some(card) = self.model.cards.iter().find(|c| (c.hwnd, c.pid) == id) else { return };
        let title = card.title.clone();
        let icon = a.icons.get(&card.key, &card.exe, id.0, 64);
        let g = a.g;
        let dusty = a.fx == 1;
        if dusty && self.dots.is_none() {
            let body = if g.lit() { [230, 235, 240] } else { [59, 74, 108] };
            if let (Some(a), Some(b)) =
                (g.bitmap(32, &dust::texture(body)), g.bitmap(32, &dust::texture([250, 250, 255])))
            {
                self.dots = Some([a, b]);
            }
        }
        let seed = (id.0 as u64).rotate_left(17) ^ id.1 as u64;
        let pic = if a.pics { self.pic(g, id.0) } else { None };
        let (mut grains, mut shatter) = (Vec::new(), dust::Shatter::default());
        if dusty {
            grains = dust::field(rect.w, rect.h, seed);
        } else {
            // 同时关很多扇窗时每张少分一些，总绘制量不跟着翻倍
            let q = panel::picture(panel::tile(rect), pic.as_ref(), a.live);
            shatter = dust::Shatter::new(q.w, q.h, (900 / (1 + self.departures.len())).max(260), seed);
        }
        self.departures.push(Departure {
            id, rect, start: Instant::now(), secs: a.secs, title, pic, icon, live: a.live, fresh: 3, asked: true, grains: grains.into(), shatter: shatter.into(),
        });
    }
}
/// 关闭动画要用到的界面资源
struct Leave<'a> {
    g: &'a crate::gfx::Gfx,
    icons: &'a crate::app::Icons,
    fx: u8,
    secs: f32,
    pics: bool,
    live: bool,
}
#[derive(Clone, Debug)]
pub struct Motion {
    from: R,
    to: R,
    bounds: R,
    start: std::time::Instant,
    secs: f32,
}
impl Motion {
    fn progress(&self) -> f32 {
        (self.start.elapsed().as_secs_f32() / self.secs).min(1.)
    }
    fn rect(&self) -> R {
        let k = 1. - (1. - self.progress()).powi(3);
        R::new(
            self.from.x + (self.to.x - self.from.x) * k,
            self.from.y + (self.to.y - self.from.y) * k,
            self.to.w,
            self.to.h,
        )
    }
}
/// 选框的弹簧，参数同 Wisp。连按时换目标不清速度，移动不会一顿一顿
#[derive(Clone, Debug)]
pub struct Glide {
    at: (f32, f32),
    v: (f32, f32),
    to: R,
    last: Instant,
}
impl Glide {
    fn new(from: R, to: R) -> Glide {
        Glide { at: (from.x, from.y), v: (0., 0.), to, last: Instant::now() }
    }
    pub(crate) fn rect(&self) -> R {
        R { x: self.at.0, y: self.at.1, ..self.to }
    }
    fn step(&mut self) -> bool {
        // 偶尔慢一帧时不跳掉一大截
        let dt = self.last.elapsed().as_secs_f32().min(0.034);
        self.last = Instant::now();
        self.go(dt)
    }
    /// 前进 dt 秒，停稳后返回真
    fn go(&mut self, dt: f32) -> bool {
        const W: f32 = std::f32::consts::TAU / 0.22;
        const Z: f32 = 0.82;
        let wd = W * (1. - Z * Z).sqrt();
        let (sin, cos) = (wd * dt).sin_cos();
        let e = (-Z * W * dt).exp();
        let axis = |at: &mut f32, v: &mut f32, to: f32| {
            let a = *at - to;
            let b = (*v + Z * W * a) / wd;
            let x = e * (a * cos + b * sin);
            *v = e * wd * (b * cos - a * sin) - Z * W * x;
            *at = to + x;
            x.abs() < 0.3 && v.abs() < 10.
        };
        let x = axis(&mut self.at.0, &mut self.v.0, self.to.x);
        let y = axis(&mut self.at.1, &mut self.v.1, self.to.y);
        if x && y {
            self.at = (self.to.x, self.to.y);
        }
        x && y
    }
}
fn valid(c: &Card) -> bool {
    valid_window(c.hwnd, c.pid)
}
fn valid_window(hwnd: isize, pid: u32) -> bool {
    let h = tasks::hw(hwnd);
    pid != 0 && taskbar::pid_of(h) == pid && unsafe { IsWindowVisible(h).as_bool() }
}
fn foreground() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}
// 首个 Tab 已被钩子吞掉，系统不认为本进程刚收到过输入，会拒绝 SetForegroundWindow。
// 补发一个不移动、不点击的鼠标事件来取得前台许可。
fn claim_foreground() {
    if cfg!(feature = "shot") {
        return;
    }
    let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    // 输入是异步生效的
    std::thread::sleep(std::time::Duration::from_millis(5));
}
fn card(w: &tasks::Win, name: Option<&str>) -> Card {
    let exe = w.exe.rsplit('\\').next().unwrap_or("");
    let stem = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    let app = name.filter(|n| !n.is_empty()).unwrap_or(if stem.is_empty() { &w.title } else { stem });
    Card {
        hwnd: w.hwnd,
        pid: w.pid,
        key: w.key.clone(),
        exe: w.exe.clone(),
        title: w.title.clone(),
        app: app.into(),
        search: format!("{} {} {} {}", app, exe, w.aumid, w.title).to_lowercase(),
        minimized: unsafe { IsIconic(tasks::hw(w.hwnd)).as_bool() },
    }
}
impl App {
    pub fn switch_open(&self) -> bool {
        matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Switcher(_)))
    }
    fn session(&mut self) -> Option<&mut Session> {
        match &mut self.pop.as_mut()?.kind {
            Kind::Switcher(s) => Some(s),
            _ => None,
        }
    }
    /// 只看当前显示器时返回那块屏：面板开着以面板所在屏为准，否则看鼠标
    fn switch_mon(&self) -> Option<isize> {
        if !self.cfg.switch_mon {
            return None;
        }
        let panel = PANEL.load(SeqCst);
        let mon = Some(unsafe {
            if panel != 0 {
                MonitorFromWindow(tasks::hw(panel), MONITOR_DEFAULTTONEAREST)
            } else {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
            }
        }
        .0 as isize);
        // 这块屏上没有窗口时列出全部，免得按了没反应
        mon.filter(|_| self.wins.iter().any(|w| self.switch_wants(w, mon)))
    }
    fn switch_wants(&self, w: &tasks::Win, mon: Option<isize>) -> bool {
        let h = tasks::hw(w.hwnd);
        (!self.cfg.switch_here || !w.other_desktop)
            && (self.cfg.switch_min || !unsafe { IsIconic(h) }.as_bool())
            && mon.is_none_or(|m| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize == m)
    }
    pub fn switch_inventory(&self) {
        // 鼠标随时会换屏，能不能接管不看显示器筛选
        inventory(self.wins.iter().any(|w| self.switch_wants(w, None)));
    }
    /// 0 抓好的画面，1 DWM 实时画面，2 应用图标。关掉窗口预览后不留画面，改用实时的
    pub(crate) fn switch_view(&self) -> u8 {
        if self.cfg.switch_view == 0 && !self.cfg.previews { 1 } else { self.cfg.switch_view }
    }
    fn switch_pics(&self) -> bool {
        self.switch_view() != 2 && self.cfg.previews
    }
    // 先用手头的画面立即显示，再请后台给这一页补新的。renew 为假时只补还没有的
    fn switch_shoot(&mut self, renew: bool) {
        if !self.switch_pics() {
            return;
        }
        let grid = self.switch_grid();
        let Some(Popup { kind: Kind::Switcher(s), .. }) = &self.pop else { return };
        let now = Instant::now();
        let page: Vec<isize> = grid.positions(s).into_iter().map(|((h, _), _)| h).collect();
        for h in page {
            let w = tasks::hw(h);
            let fresh = tasks::has_shot(h) && (!renew || self.shots.get(&h).is_some_and(|t| now.duration_since(*t).as_millis() < 1500));
            if !fresh && !unsafe { IsIconic(w) }.as_bool() && !tasks::self_drawn(w) {
                self.shots.insert(h, now);
                tasks::shoot(h);
            }
        }
    }
    fn switch_shot(&mut self, h: isize) {
        if !self.switch_pics() {
            return;
        }
        let (grid, live) = (self.switch_grid(), self.switch_view() == 1);
        let Some(s) = self.session() else { return };
        s.pics.get_mut().remove(&h);
        if live && !s.under {
            return;
        }
        let Some((_, r)) = grid.positions(s).into_iter().find(|((v, _), _)| *v == h) else { return };
        s.include(r.inset(-10.));
        // 动画进行中下一帧自然会画到
        if !s.animating() {
            self.draw_pop();
        }
    }
    fn switch_cards(&self) -> Vec<Card> {
        let mon = self.switch_mon();
        let mut wins: Vec<_> = self.wins.iter().filter(|w| self.switch_wants(w, mon)).collect();
        wins.sort_unstable_by_key(|w| w.z_order);
        // Dock 找不到显示名称时会借用首个窗口标题，不能当成同组所有窗口的应用名。
        let names: std::collections::HashMap<_, _> = crate::dock::flat(&self.dock.items)
            .chain(&self.dock.others)
            .filter(|i| i.pinned || !i.borrowed)
            .map(|i| (i.key.as_str(), i.name.as_str()))
            .collect();
        wins.into_iter().map(|w| card(w, names.get(w.key.as_str()).copied())).collect()
    }
    pub fn switch_refresh(&mut self) {
        self.switch_sync(false);
    }
    fn switch_sync(&mut self, force: bool) {
        if !self.switch_open() {
            return;
        }
        // 刷新通知也可能仅仅是焦点改变。窗口清单仍按句柄排序，未变化时不重建标题、搜索串和分组。
        if let Some(Popup { kind: Kind::Switcher(s), .. }) = &self.pop {
            let mon = self.switch_mon();
            let eligible = |w: &tasks::Win| self.switch_wants(w, mon);
            if !force && self.wins.iter().filter(|w| eligible(w)).count() == s.model.cards.len()
                && s.model.cards.iter().all(|c| {
                    self.wins.binary_search_by_key(&c.hwnd, |w| w.hwnd).is_ok_and(|i| {
                        let w = &self.wins[i];
                        eligible(w)
                            && w.pid == c.pid
                            && w.key == c.key
                            && w.title == c.title
                            && unsafe { IsIconic(tasks::hw(w.hwnd)).as_bool() } == c.minimized
                    })
                })
            {
                return;
            }
        }
        let mut cards = self.switch_cards();
        let grid = self.switch_grid();
        // 不许留画面时，实时画面跟不上滑动，直接换位
        let slide = crate::fade::on() && (self.switch_view() != 1 || self.switch_pics());
        let s = self.session().unwrap();
        cards.retain(valid);
        // 还在碎的卡片先占着原位，散完再让别的卡片补过来
        for d in &s.departures {
            if !cards.iter().any(|c| (c.hwnd, c.pid) == d.id) {
                cards.extend(s.model.cards.iter().find(|c| (c.hwnd, c.pid) == d.id).cloned());
            }
        }
        // 不跟随 Z 序重排。打开后新增的窗口放在最后。
        let rank: std::collections::HashMap<_, _> =
            s.model.cards.iter().enumerate().map(|(i, c)| ((c.hwnd, c.pid), i)).collect();
        cards.sort_by_key(|c| rank.get(&(c.hwnd, c.pid)).copied().unwrap_or(usize::MAX));
        if cards == s.model.cards {
            return;
        }
        if cards.is_empty() && s.departures.is_empty() {
            return self.close_pop_ex(false);
        }
        let reflow = slide && s.model.cards.iter().any(|o| !cards.iter().any(|c| (c.hwnd, c.pid) == (o.hwnd, o.pid)));
        let old = if reflow { grid.positions(s) } else { Vec::new() };
        s.veil &= !s.shifts.is_empty();
        s.under |= reflow;
        s.settle = 0;
        s.shifts.clear();
        s.room = s.room.max(cards.len());
        s.model.replace(cards);
        let grid = self.switch_grid();
        let s = self.session().unwrap();
        if reflow {
            let start = Instant::now();
            for (id, to) in grid.positions(s) {
                let Some(&(_, from)) = old.iter().find(|(key, _)| *key == id) else { continue };
                if from.y != to.y || from.x != to.x {
                    let (x, y) = (from.x.min(to.x), from.y.min(to.y));
                    let bounds = R::new(x, y, to.w + (from.x - to.x).abs(), to.h + (from.y - to.y).abs()).inset(-22.);
                    s.shifts.push((id.0, Motion { from, to, bounds, start, secs: 0.26 }));
                }
            }
        }
        s.pressed = None;
        s.group_start = 0;
        s.motion = None;
        self.switch_redraw();
        // 换名单要整页重画，这段时间不算进补位动画，否则第一步就跳一大截
        if let Some(s) = self.session() {
            s.hold_shifts();
        }
    }
    pub fn switch_event(&mut self, id: usize, key: u16) {
        if key == SHOT {
            self.on_pop(|a| {
                let open = a.switch_open();
                if open { a.switch_shot(id as isize); }
                open
            });
            return;
        }
        if !enabled() || id == 0 {
            return;
        }
        let first = key & FIRST != 0;
        let key = key & !FIRST;
        if self.on_pop(|a| {
            let hold = a.cfg.switch_hold;
            let Some(s) = a.session() else { return false };
            if s.id != id {
                if first && s.model.pinned && matches!(key, NEXT | PREV | SAME | SAME_BACK) {
                    s.id = id;
                    // 没在搜索时重新按 Alt+Tab，松开照常切换
                    if s.model.query.is_empty() {
                        s.model.pinned = false;
                        a.switch_redraw();
                    }
                } else {
                    return false;
                }
            }
            if key == RELEASE {
                let Some(s) = a.session().filter(|s| !s.model.pinned) else { return true };
                if !hold {
                    s.model.pinned = true;
                    a.switch_redraw();
                } else {
                    if s.model.release().is_some_and(|c| c.hwnd != s.tucked) {
                        a.switch_commit();
                    }
                    // 没有可切换的窗口时也要收起
                    if a.switch_open() {
                        a.close_pop();
                    }
                }
            } else {
                a.switch_key(key);
            }
            true
        }) {
            return;
        }
        if self.switching.as_ref().is_some_and(|s| s.id == id) {
            match key {
                // 关掉「松开 Alt 时切换」后，短按也只打开面板等待确认
                RELEASE if !self.cfg.switch_hold => {
                    self.switch_show();
                    self.on_pop(|a| {
                        let Some(s) = a.session() else { return false };
                        s.model.pinned = true;
                        a.switch_redraw();
                        true
                    });
                }
                RELEASE | 13 | 27 => {
                    let s = self.switching.take().unwrap();
                    self.untimer(T_SHOW);
                    end(id);
                    if key != 27 && foreground() == s.origin && valid_window(s.target.0, s.target.1) {
                        claim_foreground();
                        tasks::activate(s.target.0);
                    }
                }
                _ => {
                    self.switch_show();
                    self.on_pop(|a| a.switch_key(key));
                }
            }
            return;
        }
        if !first || !matches!(key, NEXT | PREV | SAME | SAME_BACK) {
            return;
        }
        // 前台变化通知会合并 60ms，连按时以此刻的前台为准。
        let current = foreground();
        if self.wins.iter().any(|w| w.hwnd == current) {
            self.mru.retain(|&h| h != current);
            self.mru.insert(0, current);
            self.mru.truncate(64);
        }
        let same = matches!(key, SAME | SAME_BACK);
        let back = matches!(key, PREV | SAME_BACK);
        let group = self.wins.iter().find(|w| same && w.hwnd == current).map(|w| &w.key);
        if same && group.is_none() {
            end(id);
            return;
        }
        let mon = self.switch_mon();
        let eligible = self
            .wins
            .iter()
            .filter(|w| self.switch_wants(w, mon) && group.is_none_or(|k| k == &w.key));
        let Some(target) = model::quick(eligible.map(|w| (w.hwnd, w.pid, w.z_order)), &self.mru, current, back) else {
            end(id);
            return;
        };
        self.switching = Some(Pending { id, origin: current, same, back, target });
        // 快按走直接激活路径，不创建窗口、不申请缩略图。
        self.timer(T_SHOW, (self.cfg.switch_wait as u32).max(10));
    }
    /// 单独配置的快捷键直接打开可输入的常驻搜索，不依赖 Alt 钩子。
    pub fn switch_search(&mut self) {
        if self.on_pop(|a| {
            if !a.switch_open() {
                return false;
            }
            a.close_pop();
            true
        }) {
            return;
        }
        let mut model = Model::start(self.switch_cards(), &self.mru, foreground(), false, false);
        if model.cards.is_empty() {
            return;
        }
        model.pinned = true;
        let s = Box::new(Session { id: SERIAL.fetch_add(1, SeqCst), model, ..Default::default() });
        self.present_switcher(s);
    }
    pub fn switch_show(&mut self) {
        self.untimer(T_SHOW);
        let Some(s) = self.switching.take() else { return };
        let id = s.id;
        if !enabled() || foreground() != s.origin {
            end(id);
            return;
        }
        let mut model = Model::start(self.switch_cards(), &self.mru, s.origin, s.same, s.back);
        if model.cards.is_empty() {
            end(id);
            return;
        }
        // 前台窗口可能在另一块屏上，不在卡片里，仍按它的应用筛选
        if s.same && model.filter.is_none() {
            model.filter = self.wins.iter().find(|w| w.hwnd == s.origin).map(|w| w.key.clone());
            model.find();
        }
        if let Some(i) = model.visible.iter().position(|&i| (model.cards[i].hwnd, model.cards[i].pid) == s.target) {
            model.index = i;
        }
        self.present_switcher(Box::new(Session { id, model, ..Default::default() }));
    }
    fn present_switcher(&mut self, mut s: Box<Session>) {
        let id = s.id;
        s.room = s.model.cards.len();
        let to = self.mouse_view();
        crate::winkey::renew();
        claim_foreground();
        self.at_view(to, |a| {
            a.open(Kind::Switcher(s), At::Center);
            if let Some(p @ Popup { kind: Kind::Switcher(_), .. }) = &mut a.pop {
                let h = p.surf.hwnd.0 as isize;
                PANEL.store(h, SeqCst);
                p.skip_move = Some(crate::dock::cursor_pt());
                if !cfg!(feature = "shot") && foreground() != h {
                    // 偶尔第一次仍被拒绝，最多再等 40ms
                    for _ in 0..8 {
                        claim_foreground();
                        tasks::front(h);
                        if foreground() == h {
                            break;
                        }
                    }
                    if foreground() != h {
                        a.close_pop_ex(false);
                    }
                }
            } else {
                end(id);
            }
            a.switch_shoot(a.switch_view() == 0);
        });
    }
    fn switch_commit(&mut self) {
        let Some(p) = self.pop.as_ref() else { return };
        let Kind::Switcher(s) = &p.kind else { return };
        if foreground() != p.surf.hwnd.0 as isize {
            return self.close_pop_ex(false);
        }
        let Some(c) = s.model.selected() else { return };
        if s.closing(c) {
            return;
        }
        if !valid(c) {
            return self.close_pop();
        }
        let h = c.hwnd;
        claim_foreground();
        tasks::activate(h);
        self.close_pop_ex(false);
    }
    // 自检只模拟卡片离场，不向任何窗口发送关闭请求。
    #[cfg(feature = "shot")]
    pub fn switch_dust_preview(&mut self, most: usize) -> usize {
        let grid = self.switch_grid();
        let leave = Leave { g: &self.g, icons: &self.icons, fx: self.cfg.switch_fx, secs: self.cfg.switch_secs, pics: self.switch_pics(), live: self.switch_view() == 1 };
        let Some(Popup { kind: Kind::Switcher(s), .. }) = &mut self.pop else { return 0 };
        for (id, q) in grid.positions(s).into_iter().take(dust::LIMIT.min(most)) {
            s.depart(&leave, id, q);
        }
        let n = s.departures.len();
        self.switch_redraw();
        n
    }
    pub fn switch_tick(&mut self) {
        let grid = self.switch_grid();
        let Some(s) = self.session() else { return };
        if !s.animating() {
            return;
        }
        if let Some(mut m) = s.motion.take() {
            // 只重画这一帧经过的卡片，跨行时也不用重画整页
            let was = m.rect();
            let done = m.step();
            s.include(grid.touched(was));
            s.include(grid.touched(m.rect()));
            if !done {
                s.motion = Some(m);
            }
        }
        // 先原地藏好实时画面，下一帧才开始移动
        let hold = !s.shifts.is_empty() && !std::mem::replace(&mut s.veil, true);
        if hold {
            s.hold_shifts();
        }
        for i in 0..s.shifts.len() {
            s.include(s.shifts[i].1.bounds);
        }
        s.shifts.retain(|(_, m)| m.progress() < 1.);
        let mut clear = false;
        if s.under && s.shifts.is_empty() {
            s.settle += 1;
            // 撤掉垫着的画面，它和实时画面比例不同时会从两侧露出来
            clear = s.settle > 3;
            s.under = !clear;
        }
        for d in s.departures.iter_mut().filter(|d| d.fresh > 0) {
            d.fresh -= 1;
            d.start = Instant::now();
        }
        let (mut restore, mut gone) = (false, false);
        for i in (0..s.departures.len()).rev() {
            let d = &s.departures[i];
            let (rect, done) = (d.rect, d.progress() >= 1.);
            s.include(rect.inset(-dust::REACH));
            if done {
                let id = s.departures.swap_remove(i).id;
                match s.model.cards.iter().find(|c| (c.hwnd, c.pid) == id) {
                    Some(c) if valid(c) => restore = true,
                    Some(_) => gone = true,
                    None => {}
                }
            }
        }
        if gone {
            self.switch_sync(true);
            // 关掉的是最后一扇时面板已经收起
            if !self.switch_open() {
                return;
            }
        }
        let s = self.session().unwrap();
        if s.model.cards.is_empty() && s.departures.is_empty() {
            return self.close_pop_ex(false);
        }
        // 关闭被取消或窗口仍在等待保存确认，恢复点击区和缩略图。
        if clear || restore || s.model.visible.is_empty() && s.departures.is_empty() {
            s.dirty = None;
            s.pressed = None;
        }
        self.draw_pop();
        if self.session().is_some_and(|s| s.ask_close(false)) {
            // 趁碎裂的工夫给其他卡片抓好画面，补位时要用
            self.switch_shoot(true);
            self.timer(crate::app::T_REFRESH, 100);
        }
        if hold {
            if let Some(s) = self.session() {
                s.hold_shifts();
            }
        }
    }
    fn switch_redraw(&mut self) {
        if let Some(p) = &mut self.pop {
            if let Kind::Switcher(s) = &mut p.kind {
                s.pressed = None;
                if s.dirty.is_none() {
                    s.motion = None;
                }
            }
            p.switch_reset_hover();
        }
        self.draw_pop();
        if self.session().is_some_and(|s| s.model.pinned) {
            self.apps_focus();
        }
    }
    pub fn switch_key(&mut self, key: u16) {
        if !self.switch_open() {
            return;
        }
        if self.sub.is_some() {
            self.sub = None;
            if key == VK_ESCAPE.0 {
                return;
            }
        }
        let grid = self.switch_grid();
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let nums = self.cfg.switch_nums;
        let session = self.session().unwrap();
        session.tucked = 0;
        let m = &mut session.model;
        if matches!(key, NEXT | PREV | SAME | SAME_BACK) {
            let had_selection = m.selected().is_some();
            if m.change_scope(matches!(key, SAME | SAME_BACK)) {
                let delta = if matches!(key, PREV | SAME_BACK) { -1 } else { 1 };
                if had_selection {
                    m.step(delta);
                }
                session.skip_closing(delta);
                session.shifts.clear();
                session.dirty = None;
                return self.switch_redraw();
            }
        }
        let old = m.index;
        match VIRTUAL_KEY(key) {
            VK_ESCAPE => return self.close_pop(),
            VK_RETURN => return self.switch_commit(),
            VK_PROCESSKEY => {
                m.pinned = true;
                return;
            }
            VK_BACK => {
                session.shifts.clear();
                m.pinned = true;
                m.query.pop();
                m.find();
            }
            VK_TAB => m.step(if shift { -1 } else { 1 }),
            VK_LEFT | VIRTUAL_KEY(PREV) | VIRTUAL_KEY(SAME_BACK) => m.step(-1),
            VK_RIGHT | VIRTUAL_KEY(NEXT) | VIRTUAL_KEY(SAME) => m.step(1),
            VK_UP | VK_DOWN => m.vertical(grid.cols, key == VK_DOWN.0),
            VK_F if ctrl => {
                m.pinned = true;
                return self.switch_redraw();
            }
            VK_M if ctrl => {
                if let Some(c) = m.selected().filter(|c| !c.minimized) {
                    let h = c.hwnd;
                    return self.switch_click(Some(Act::Min(h)));
                }
                return;
            }
            VK_W if ctrl => {
                if let Some(c) = m.selected() {
                    let h = c.hwnd;
                    return self.switch_click(Some(Act::CloseWin(h)));
                }
                return;
            }
            _ if key & ALT_NUMBER != 0 && (49..=57).contains(&(key & !ALT_NUMBER)) => {
                let i = ((key & !ALT_NUMBER) - 49) as usize;
                if nums && i < m.visible.len() {
                    m.index = i;
                    return self.switch_commit();
                }
                return;
            }
            _ => return,
        }
        if key != VK_BACK.0 {
            if old == m.index {
                return;
            }
            // 关闭中的空槽没有点击区域，不能再用命中列表下标定位卡片。
            if !session.departures.is_empty() || !session.shifts.is_empty() {
                let backward = matches!(VIRTUAL_KEY(key), VK_LEFT | VK_UP | VIRTUAL_KEY(PREV) | VIRTUAL_KEY(SAME_BACK))
                    || (key == VK_TAB.0 && shift);
                session.skip_closing(if backward { -1 } else { 1 });
                session.shifts.clear();
                return self.switch_redraw();
            }
            // 同页只提交新旧选框和之前悬停的区域，连按时从动画当前位置继续。
            let n = grid.size();
            if old / n == m.index / n {
                let (a, b) = (grid.slot(old % n), grid.slot(m.index % n));
                let mut glide = session.motion.take().unwrap_or_else(|| Glide::new(a, b));
                glide.to = b;
                for r in [a, b, glide.rect()] {
                    session.include(grid.touched(r));
                }
                if crate::fade::on() {
                    session.motion = Some(glide);
                }
                self.pop.as_mut().unwrap().switch_hover_damage();
            }
        }
        self.switch_redraw();
    }
    pub fn switch_char(&mut self, c: u16) {
        let Some(s) = self.session() else { return };
        if c < 32 && c != 22 || c == 127 {
            return;
        }
        let m = &mut s.model;
        m.pinned = true;
        if (0xd800..=0xdbff).contains(&c) {
            s.high = Some(c);
            return;
        }
        if c == 22 {
            m.query.extend(tasks::clip_text().chars().take(128));
        } else {
            m.query.extend(char::decode_utf16(s.high.take().into_iter().chain([c])).flatten());
        }
        s.shifts.clear();
        m.query = m.query.chars().take(128).collect();
        m.find();
        self.switch_redraw();
    }
    pub fn switch_click(&mut self, hit: Option<Act>) {
        let leave = Leave { g: &self.g, icons: &self.icons, fx: self.cfg.switch_fx, secs: self.cfg.switch_secs, pics: self.switch_pics(), live: self.switch_view() == 1 };
        let Some(Popup { kind: Kind::Switcher(s), hits, .. }) = &mut self.pop else { return };
        let m = &mut s.model;
        match hit {
            Some(Act::SwitchMore) => {
                use crate::popup::{mi, sep};
                m.pinned = true;
                let menu = vec![
                    mi(t!("switch.refresh"), Act::Reload),
                    mi(t!("switch.minimize"), Act::SwitchMinimizeDisplay),
                    sep(),
                    mi(t!("switch.title"), Act::Goto(crate::settings::SWITCHER)),
                ];
                let (x, y) = self.pop.as_ref().unwrap().mouse;
                self.open_sub(menu, (x * self.scale) as i32, (y * self.scale) as i32);
                return;
            }
            Some(Act::Goto(page)) => {
                self.close_pop_ex(false);
                self.home(|a| {
                    a.open_prefs();
                    a.in_prefs(|a| a.setting(Act::Tab(page)));
                });
                return;
            }
            Some(Act::Activate(h)) => {
                if let Some(i) = m.visible.iter().position(|&j| m.cards[j].hwnd == h) {
                    m.index = i;
                    return self.switch_commit();
                }
                return;
            }
            Some(Act::CloseWin(h) | Act::Min(h)) => {
                let Some(c) = m.cards.iter().find(|c| c.hwnd == h && valid(c)) else { return };
                let id = (h, c.pid);
                if s.departures.iter().any(|d| d.id == id) {
                    return;
                }
                if matches!(hit, Some(Act::Min(_))) {
                    tasks::minimize(h);
                    // 否则松开 Alt 又把它还原了
                    if m.selected().is_some_and(|c| c.hwnd == h) {
                        let open = |c: &Card| c.hwnd != h && !unsafe { IsIconic(tasks::hw(c.hwnd)) }.as_bool();
                        let found = (0..m.visible.len()).any(|_| {
                            m.step(1);
                            m.selected().is_some_and(open)
                        });
                        s.tucked = if found { 0 } else { h };
                    }
                } else {
                    let n = s.departures.len();
                    if let Some(&(rect, _)) = hits.iter().find(|(_, a)| matches!(a,Act::Activate(v) if *v==h)) {
                        s.depart(&leave, id, rect);
                        s.skip_closing(1);
                    }
                    match s.departures.get_mut(n) {
                        Some(d) => d.asked = false,
                        None => tasks::close(h),
                    }
                }
                self.timer(crate::app::T_REFRESH, 100);
            }
            Some(Act::Tab(offset)) => {
                s.group_start = offset;
            }
            Some(Act::AppsFocus) => m.pinned = true,
            Some(Act::AppsClear) => {
                s.shifts.clear();
                m.pinned = true;
                m.query.clear();
                m.find();
            }
            Some(Act::App(key)) => {
                s.shifts.clear();
                s.tucked = 0;
                m.filter = if m.filter.as_ref() == Some(&key) || key.is_empty() { None } else { Some(key) };
                m.find();
            }
            _ => return,
        }
        self.switch_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn holding_tab_steps_at_a_readable_pace() {
        // 真实长按只有按下；远程控制可能每次都带松开
        for held in [true, false] {
            let mut p = Pace::default();
            assert!(p.step(9, false, 1000));
            let steps = (1..=60).filter(|i| p.step(9, held, 1400 + i * 33)).count();
            assert!((7..=9).contains(&steps), "{steps}");
        }
        // 手动连按一次不丢
        let mut p = Pace::default();
        assert!((0..8).all(|i| p.step(9, false, 1000 + i * 90)));
        assert!(p.step(37, false, 1640));
    }
    #[test]
    fn own_grave_hotkey_wins() {
        let keys = |s: &str| same_keys(&Config::parse(s));
        assert_eq!(keys("hotkey=ctrl+alt+`|:apps\nhotkey=alt+q|:apps"), [true, true]);
        assert_eq!(keys("hotkey=alt+`|:apps"), [false, true]);
        assert_eq!(keys("hotkey=shift+alt+`|:apps"), [true, false]);
        assert_eq!(keys("switch_same=0"), [false, false]);
    }
}
