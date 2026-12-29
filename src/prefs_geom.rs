//! 鼠标和显示器边界用桌面物理像素，窗口内容与标题栏抓取高度用逻辑单位。
use windows::Win32::Foundation::RECT;

// 标题栏与屏幕相交后，Dock 的任一侧留下连续的可拖区域即可。
pub fn reachable(r: RECT, dock: Option<RECT>, scale: f32) -> bool {
    let w = (64. * scale).round() as i32;
    let h = (12. * scale).round() as i32;
    if r.right - r.left < w || r.bottom - r.top < h {
        return false;
    }
    dock.is_none_or(|d| {
        d.right <= d.left || d.bottom <= d.top
            || d.left - r.left >= w || r.right - d.right >= w
            || d.top - r.top >= h || r.bottom - d.bottom >= h
    })
}
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub origin: (i32, i32),
    pub size: (i32, i32),
    pub scale: f32,
}
impl Screen {
    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        let (l, t) = self.origin;
        x >= l && y >= t && x < l + self.size.0 && y < t + self.size.1
    }
    pub fn local(self, (x, y): (i32, i32)) -> (f32, f32) {
        (
            (x - self.origin.0) as f32 / self.scale,
            (y - self.origin.1) as f32 / self.scale,
        )
    }
    pub fn pixels(self, (x, y): (f32, f32)) -> (i32, i32) {
        (
            self.origin.0 + (x * self.scale).round() as i32,
            self.origin.1 + (y * self.scale).round() as i32,
        )
    }
    // 横向锚点保留标题栏上的比例，纵向保留逻辑距离。一直使用按下时的锚点，反复跨屏不累积舍入误差。
    pub fn grab(self, anchor: (f32, f32), width: f32) -> (i32, i32) {
        (
            (anchor.0 * (width * self.scale).round()).round() as i32,
            (anchor.1 * self.scale).round() as i32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOME: Screen = Screen {
        origin: (0, 0),
        size: (1920, 1080),
        scale: 1.0,
    };
    #[test]
    fn dock_can_cover_the_remaining_title_strip() {
        let strip = RECT { left: -1280, top: 200, right: -1184, bottom: 260 };
        let dock = RECT { left: -1280, top: 150, right: -1170, bottom: 700 };
        assert!(reachable(strip, None, 1.5));
        assert!(!reachable(strip, Some(dock), 1.5));
        assert!(reachable(RECT { right: -1074, ..strip }, Some(dock), 1.5));
        assert!(reachable(strip, Some(RECT { top: 218, ..dock }), 1.5));
        assert!(!reachable(strip, Some(RECT { top: 217, ..dock }), 1.5));
    }
    #[test]
    fn seams_and_negative_desktop() {
        for (origin, pt) in [
            ((-1920, 0), (-1, 500)),
            ((1920, 0), (1920, 500)),
            ((0, -1080), (555, -1)),
            ((0, 1080), (500, 1080)),
        ] {
            let other = Screen { origin, ..HOME };
            assert!(other.contains(pt) && !HOME.contains(pt));
            assert_eq!(other.pixels(other.local(pt)), pt);
        }
    }
    #[test]
    fn dragging_roundtrips_without_pixel_drift() {
        let anchor = (643. / 984., 31.);
        for scale in [1., 1.25, 1.5, 1.75, 2., 1.] {
            let d = Screen {
                origin: (-2560, -440),
                size: (2560, 1440),
                scale,
            };
            let width = if scale > 1.5 { 850. } else { 984. };
            let (x, y) = d.grab(anchor, width);
            let top_left = (-1000 - x, 50 - y);
            assert_eq!(d.pixels(d.local(top_left)), top_left);
            assert!((y as f32 / scale - 31.).abs() <= 0.5);
            assert!((x as f32 - anchor.0 * width * scale).abs() <= 0.51);
        }
        assert_eq!(HOME.grab(anchor, 984.), (643, 31));
    }
}
