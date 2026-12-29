//! 一轮切换固定顺序，按键只移动索引。搜索和窗口变动才重建可见列表。
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub hwnd: isize,
    pub pid: u32,
    pub key: String,
    pub exe: String,
    pub app: String,
    pub title: String,
    pub search: String,
    pub minimized: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub cards: Vec<Card>,
    pub visible: Vec<usize>,
    pub groups: Vec<usize>,
    pub counts: Vec<usize>,
    pub index: usize,
    pub filter: Option<String>,
    pub query: String,
    pub pinned: bool,
    // 字面匹配未命中时才转拼音，连续输入复用读音。
    readings: std::collections::HashMap<usize, String>,
    use_app_name: Vec<bool>,
}

/// 不创建卡片的快切路径。按最近使用顺序排列，冷启动缺少历史的窗口按 Z 序补齐。
pub fn quick(
    windows: impl Iterator<Item = (isize, u32, usize)>,
    mru: &[isize],
    origin: isize,
    back: bool,
) -> Option<(isize, u32)> {
    let mut best = None;
    let mut current = None;
    for (h, pid, z) in windows {
        if h == origin {
            current = Some((h, pid));
            continue;
        }
        let key = (mru.iter().position(|&v| v == h).unwrap_or(usize::MAX), z);
        if best.is_none_or(|(k, _)| if back { key > k } else { key < k }) {
            best = Some((key, (h, pid)));
        }
    }
    best.map(|(_, v)| v).or(current)
}

impl Model {
    pub fn start(mut cards: Vec<Card>, mru: &[isize], origin: isize, same: bool, back: bool) -> Self {
        cards.sort_by_key(|w| {
            if w.hwnd == origin {
                0
            } else {
                mru.iter().position(|&h| h == w.hwnd).map_or(usize::MAX, |i| i + 1)
            }
        });
        let filter = if same { cards.iter().find(|w| w.hwnd == origin).map(|w| w.key.clone()) } else { None };
        let mut m = Self { filter, ..Self::default() };
        m.replace(cards);
        if back || m.selected().is_some_and(|c| c.hwnd == origin) {
            m.step(if back { -1 } else { 1 });
        }
        m
    }
    pub fn selected(&self) -> Option<&Card> {
        self.visible.get(self.index).map(|&i| &self.cards[i])
    }
    pub fn caption(&self, index: usize) -> &str {
        let card = &self.cards[index];
        if self.use_app_name[index] {
            &card.app
        } else {
            card.title.trim()
        }
    }
    pub fn replace(&mut self, cards: Vec<Card>) {
        let id = |c: &Card| (c.hwnd, c.pid);
        let old = self.visible.iter().map(|&i| id(&self.cards[i])).collect::<Vec<_>>();
        let index = self.index;
        self.cards = cards;
        self.readings.clear();
        self.groups.clear();
        self.counts.clear();
        let mut seen = std::collections::HashMap::new();
        for (i, c) in self.cards.iter().enumerate() {
            let group = *seen.entry(&c.key).or_insert_with(|| {
                self.groups.push(i);
                self.counts.push(0);
                self.groups.len() - 1
            });
            self.counts[group] += 1;
        }
        if self.filter.as_ref().is_some_and(|k| !seen.contains_key(k)) {
            self.filter = None;
        }
        // 窗口标题与其他应用重名时显示所属应用名。
        let names: std::collections::HashSet<_> =
            self.groups.iter().map(|&i| self.cards[i].app.to_lowercase()).collect();
        self.use_app_name = self
            .cards
            .iter()
            .map(|c| {
                let title = c.title.trim();
                title.is_empty() || names.contains(&title.to_lowercase())
            })
            .collect();
        self.find();
        // 当前窗口消失时先选后面的邻居，再往前找。
        self.index = old[index..]
            .iter()
            .chain(old[..index].iter().rev())
            .find_map(|key| self.visible.iter().position(|&i| id(&self.cards[i]) == *key))
            .unwrap_or(0);
    }
    pub fn find(&mut self) {
        let q = self.query.trim().to_lowercase();
        let words: Vec<_> = q.split_whitespace().collect();
        let readings = &mut self.readings;
        self.visible.clear();
        self.visible.extend(
            self.cards
                .iter()
                .enumerate()
                .filter(|(i, c)| {
                    self.filter.as_ref().is_none_or(|k| *k == c.key)
                        && words.iter().all(|word| {
                            if c.search.contains(word) {
                                return true;
                            }
                            if !word.bytes().all(|b| b.is_ascii_alphabetic()) {
                                return false;
                            }
                            let read = readings.entry(*i).or_insert_with(|| crate::pinyin::read(&c.search));
                            crate::pinyin::hit(&c.search, read, word).is_some()
                        })
                })
                .map(|(i, _)| i),
        );
        self.index = 0;
    }
    // Alt+反引号在当前高亮应用内切换，Alt+Tab 回到全部应用。保留搜索词和选中窗口。
    pub fn change_scope(&mut self, same: bool) -> bool {
        if same == self.filter.is_some() {
            return false;
        }
        let selected = self.visible.get(self.index).copied();
        self.filter = if same {
            let Some(i) = selected else { return false };
            Some(self.cards[i].key.clone())
        } else {
            None
        };
        self.find();
        if let Some(i) = selected {
            self.index = self.visible.iter().position(|&j| j == i).unwrap_or(0);
        }
        true
    }
    pub fn step(&mut self, delta: isize) {
        let n = self.visible.len();
        if n > 0 {
            self.index = (self.index as isize + delta).rem_euclid(n as isize) as usize;
        }
    }
    pub fn vertical(&mut self, cols: usize, down: bool) {
        let n = self.visible.len();
        if n == 0 {
            return;
        }
        let rows = n.div_ceil(cols);
        let row = (self.index / cols + if down { 1 } else { rows - 1 }) % rows;
        self.index = (row * cols + self.index % cols).min(n - 1);
    }
    pub fn release(&self) -> Option<&Card> {
        if self.pinned {
            None
        } else {
            self.selected()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cards() -> Vec<Card> {
        (1..=7)
            .map(|hwnd| Card {
                hwnd,
                pid: 10,
                key: (hwnd % 2).to_string(),
                exe: String::new(),
                app: String::new(),
                title: String::new(),
                search: format!("文档 abc {hwnd}"),
                minimized: false,
            })
            .collect()
    }
    #[test]
    fn switch_by_window_even_within_app() {
        let mut m = Model::start(cards(), &[1, 3, 2], 1, false, false);
        assert_eq!(m.release().unwrap().hwnd, 3);
        let buf = m.visible.as_ptr();
        for _ in 0..7000 {
            m.step(1);
        }
        assert_eq!(buf, m.visible.as_ptr());
        assert_eq!(m.index, 1);
        assert_eq!(Model::start(cards(), &[], 1, true, true).selected().unwrap().hwnd, 7);
        assert_eq!(Model::start(cards(), &[4], 0, false, false).index, 0);
    }
    #[test]
    fn scope_switch_tracks_selection_in_filtered_results() {
        let mut m = Model::start(cards(), &[], 1, false, false);
        assert_eq!(m.selected().unwrap().hwnd, 2);
        assert!(m.change_scope(true));
        assert_eq!(m.visible, [1, 3, 5]);
        m.step(1);
        assert_eq!(m.selected().unwrap().hwnd, 4);
        assert!(!m.change_scope(true));
        assert!(m.change_scope(false));
        m.step(-1);
        assert_eq!(m.selected().unwrap().hwnd, 3);
        assert!(m.change_scope(true));
        m.query = "abc 2".into();
        m.find();
        assert!(m.visible.is_empty());
        assert!(m.change_scope(false));
        assert_eq!(m.query, "abc 2");
        assert_eq!(m.selected().unwrap().hwnd, 2);
    }
    #[test]
    fn refresh_keeps_identity_and_skips_reused_handles() {
        let mut m = Model::start(cards(), &[], 1, false, false);
        let mut v = cards();
        v.remove(0);
        m.replace(v.clone());
        assert_eq!(m.selected().unwrap().hwnd, 2);
        v[0].pid += 1;
        m.replace(v);
        assert_eq!(m.selected().unwrap().hwnd, 3);
        m.replace(vec![]);
        m.step(-1);
        assert!(m.release().is_none());
    }
    #[test]
    fn input_and_filters() {
        let mut m = Model::start(cards(), &[], 1, true, false);
        m.pinned = true;
        m.query = "文档 ABC 3".into();
        m.find();
        assert_eq!(m.selected().unwrap().hwnd, 3);
        assert!(m.release().is_none());
        m.query = "2".into();
        m.find();
        assert!(m.selected().is_none());
        m.filter = None;
        m.find();
        assert_eq!(m.selected().unwrap().hwnd, 2);
    }
    #[test]
    fn cold_start_preserves_z_order_after_recent_windows() {
        let m = Model::start(cards(), &[30, 5, 1, 2], 2, false, false);
        let order = m.cards.iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!(order, [2, 5, 1, 3, 4, 6, 7]);
        assert_eq!(m.selected().unwrap().hwnd, 5);
    }
    #[test]
    fn search_stays_pinned_after_matches_disappear() {
        let mut m = Model::start(cards(), &[], 1, false, false);
        m.query = "7".into();
        m.pinned = true;
        m.find();
        m.replace(cards()[..6].to_vec());
        assert!(m.selected().is_none());
        m.replace(cards());
        assert_eq!(m.selected().unwrap().hwnd, 7);
        assert!(m.release().is_none());
    }
    #[test]
    fn repeated_navigation_is_bounded() {
        for n in 0..=7 {
            for cols in 1..=6 {
                let mut m = Model::start(cards()[..n].to_vec(), &[], 1, false, true);
                for i in 0..100 {
                    m.vertical(cols, i % 3 == 0);
                    m.step(if i % 5 == 0 { -1 } else { 1 });
                    assert_eq!(m.selected().is_some(), n != 0);
                }
            }
        }
    }
    #[test]
    fn quick_and_panel_choose_the_same_identity() {
        for origin in 0..8 {
            for same in [false, true] {
                for back in [false, true] {
                    for mru in [&[][..], &[4, 6, 3, 1][..], &[7, 1, 2, 3, 4, 5, 6][..]] {
                        let v = cards();
                        let m = Model::start(v.clone(), mru, origin, same, back);
                        let eligible =
                            v.iter().enumerate().filter(|(_, c)| !same || origin == 0 || c.hwnd % 2 == origin % 2);
                        let candidate = quick(eligible.map(|(z, c)| (c.hwnd, c.pid, z)), mru, origin, back);
                        assert_eq!(candidate, m.release().map(|c| (c.hwnd, c.pid)));
                    }
                }
            }
        }
    }
    #[test]
    fn group_counts_survive_title_search_and_follow_close() {
        let mut m = Model::start(cards(), &[], 1, false, false);
        assert_eq!(m.counts, [4, 3]);
        m.query = "abc 3".into();
        m.find();
        assert_eq!(m.counts, [4, 3]);
        m.replace(cards()[..3].to_vec());
        assert_eq!(m.counts, [2, 1]);
    }
    #[test]
    fn caption_and_search_keep_window_identity() {
        let mut v = cards();
        v[0].title = "  notes ".into();
        v[0].app = "Editor".into();
        v[1].app = "Notes".into();
        let mut m = Model::start(v, &[], 0, false, false);
        assert_eq!(m.caption(0), "Editor");
        assert!(m.readings.is_empty());
        m.query = "ABC wd 3".into();
        m.find();
        assert_eq!(m.selected().unwrap().hwnd, 3);
        assert!(m.readings.contains_key(&2));
        m.query = "wendang 3".into();
        m.find();
        assert_eq!(m.selected().unwrap().hwnd, 3);
        m.query = "3 文档".into();
        m.find();
        assert_eq!(m.selected().unwrap().hwnd, 3);
    }
    #[test]
    fn short_last_row() {
        let mut m = Model::start(cards(), &[], 0, false, false);
        m.step(3);
        m.vertical(4, true);
        assert_eq!(m.index, 6);
        m.vertical(4, false);
        assert_eq!(m.index, 2);
    }
}
