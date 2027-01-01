//! Smart layouts keep the legacy root widgets as Home. Timers live only
//! in Switch, never in JSON. One shared condition can drive several pages.
use super::{Theme, Widget};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Gpu,
}

impl Metric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Gpu => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub id: u32,
    pub metric: Metric,
    pub enter: u8,
    pub exit: u8,
    pub on: u16,
    pub off: u16,
}

impl Rule {
    pub fn new(id: u32, metric: Metric) -> Self {
        let (enter, exit) = match metric {
            Metric::Cpu => (50, 35),
            Metric::Gpu => (80, 60),
        };
        Self {
            id,
            metric,
            enter,
            exit,
            on: 10,
            off: 20,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub id: u32,
    pub name: String,
    pub widgets: Vec<Widget>,
    pub rules: Vec<u32>,
    pub any: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Smart {
    version: u8,
    pub home: String,
    pub rules: Vec<Rule>,
    /// First matching page wins. Home (id 0) is always last.
    pub pages: Vec<Page>,
}

impl Smart {
    pub fn new() -> Self {
        Self {
            version: 1,
            home: "Home".into(),
            rules: vec![Rule::new(1, Metric::Cpu), Rule::new(2, Metric::Gpu)],
            pages: vec![],
        }
    }
    pub fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        let mut pages = BTreeSet::new();
        self.version == 1
            && self
                .rules
                .iter()
                .all(|r| r.id != 0 && ids.insert(r.id) && r.exit < r.enter && r.enter <= 100)
            && self
                .pages
                .iter()
                .all(|p| p.id != 0 && pages.insert(p.id) && p.rules.iter().all(|i| ids.contains(i)))
    }
    pub fn page(&self, id: u32) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }
    pub fn label(&self, id: u32) -> &str {
        let s = self
            .page(id)
            .map_or(self.home.as_str(), |p| p.name.as_str());
        if s.trim().is_empty() { "Untitled" } else { s }
    }
    pub fn add(&mut self, name: String, widgets: Vec<Widget>, rules: Vec<u32>) -> u32 {
        let id = free_id(self.pages.iter().map(|p| p.id));
        self.pages.push(Page {
            id,
            name,
            widgets,
            rules,
            any: false,
        });
        id
    }
    pub fn add_rule(&mut self, metric: Metric) -> u32 {
        let id = free_id(self.rules.iter().map(|r| r.id));
        self.rules.push(Rule::new(id, metric));
        id
    }
    pub fn remove_rule(&mut self, id: u32) {
        self.rules.retain(|r| r.id != id);
        for p in &mut self.pages {
            p.rules.retain(|i| *i != id);
        }
    }
}

fn free_id(ids: impl Iterator<Item = u32>) -> u32 {
    let used: BTreeSet<_> = ids.collect();
    (1..)
        .find(|id| !used.contains(id))
        .expect("bounded by theme file size")
}

impl Theme {
    pub fn layout(&self, id: u32) -> &[Widget] {
        if id != 0
            && let Some(p) = self.smart.as_ref().and_then(|s| s.page(id))
        {
            return &p.widgets;
        }
        &self.widgets
    }
    pub fn layout_mut(&mut self, id: u32) -> &mut Vec<Widget> {
        if id != 0
            && let Some(p) = self
                .smart
                .as_mut()
                .and_then(|s| s.pages.iter_mut().find(|p| p.id == id))
        {
            return &mut p.widgets;
        }
        &mut self.widgets
    }
    pub fn make_home(&mut self, id: u32) {
        if let Some(s) = &mut self.smart
            && let Some(p) = s.pages.iter_mut().find(|p| p.id == id)
        {
            std::mem::swap(&mut s.home, &mut p.name);
            std::mem::swap(&mut self.widgets, &mut p.widgets);
        }
    }
    pub fn page_copy(&self, id: u32, name: String) -> Self {
        Self {
            name,
            widgets: self.layout(id).to_vec(),
            rotation: self.rotation,
            jpeg_quality: self.jpeg_quality,
            background: self.background.clone(),
            next_id: self.next_id,
            smart: None,
            preview_page: None,
        }
    }
}

/// Timers only advance on a fresh reading. A gap cannot count as evidence.
pub const STALE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Switch {
    last: Option<Instant>,
    states: BTreeMap<u32, State>,
}
struct State {
    rule: Rule,
    active: bool,
    since: Option<Instant>,
}
impl State {
    fn new(rule: Rule) -> Self {
        Self {
            rule,
            active: false,
            since: None,
        }
    }
    fn step(&mut self, now: Instant, value: Option<f64>) {
        let Some(v) = value.filter(|v| (0.0..=100.0).contains(v)) else {
            *self = Self::new(self.rule);
            return;
        };
        let (ready, delay) = if self.active {
            (v <= self.rule.exit as f64, self.rule.off)
        } else {
            (v >= self.rule.enter as f64, self.rule.on)
        };
        if !ready {
            self.since = None;
        } else if now.saturating_duration_since(*self.since.get_or_insert(now))
            >= Duration::from_secs(delay.into())
        {
            self.active = !self.active;
            self.since = None;
        }
    }
}
impl Switch {
    pub fn expire(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) > STALE)
        {
            *self = Self::default();
            return true;
        }
        false
    }
    /// Reconcile only when the document changes. Preserve unchanged timers
    /// across cosmetic edits, preview heartbeats and reordering.
    pub fn sync(&mut self, s: &Smart) {
        let current: BTreeMap<_, _> = s.rules.iter().map(|r| (r.id, *r)).collect();
        self.states
            .retain(|id, st| current.get(id) == Some(&st.rule));
    }
    pub fn update(&mut self, s: &Smart, now: Instant, readings: [Option<f64>; 2]) {
        self.expire(now);
        self.last = Some(now);
        for &rule in &s.rules {
            let state = self
                .states
                .entry(rule.id)
                .or_insert_with(|| State::new(rule));
            if state.rule != rule {
                *state = State::new(rule);
            }
            state.step(now, readings[rule.metric.index()]);
        }
    }
    pub fn winner(&self, s: &Smart) -> u32 {
        let active = |id: &u32| self.states.get(id).is_some_and(|v| v.active);
        s.pages
            .iter()
            .find(|p| {
                !p.rules.is_empty()
                    && if p.any {
                        p.rules.iter().any(active)
                    } else {
                        p.rules.iter().all(active)
                    }
            })
            .map_or(0, |p| p.id)
    }
    pub fn status(&self, id: u32) -> String {
        let Some(st) = self.states.get(&id) else {
            return "Waiting".into();
        };
        if let (Some(t), Some(now)) = (st.since, self.last) {
            let (action, delay) = if st.active {
                ("Exit", st.rule.off)
            } else {
                ("Enter", st.rule.on)
            };
            return format!(
                "{action}  {} / {delay} s",
                now.saturating_duration_since(t).as_secs()
            );
        }
        if st.active { "Active" } else { "Idle" }.into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn starter() -> Smart {
        let mut s = Smart::new();
        s.add("Both".into(), vec![], vec![1, 2]);
        s.add("Graphics".into(), vec![], vec![2]);
        s.add("Processor".into(), vec![], vec![1]);
        s
    }
    #[test]
    fn fresh_samples_confirm_edges_and_pick_one_page() {
        let mut s = starter();
        let mut r = Switch::default();
        let start = Instant::now();
        for t in 0..=75 {
            let cpu = if (15..30).contains(&t) { 50.0 } else { 35.0 };
            let gpu = if t < 30 {
                80.0
            } else if t < 55 {
                70.0
            } else {
                60.0
            };
            if t == 6 {
                s.pages[0].name = "Renamed".into();
            }
            r.update(&s, start + Duration::from_secs(t), [Some(cpu), Some(gpu)]);
            let expected = match t {
                0..=9 | 75 => 0,
                10..=24 | 50..=74 => 2,
                _ => 1,
            };
            assert_eq!(r.winner(&s), expected, "at {t}");
        }
    }
    #[test]
    fn interrupted_intervals_restart_but_cosmetic_edits_keep_progress() {
        let mut s = starter();
        let mut r = Switch::default();
        let start = Instant::now();
        for t in 0..=53 {
            let cpu = match t {
                0..=8 | 10..=20 => 90.,
                9 | 32 => 45.,
                _ => 10.,
            };
            if t == 15 || t == 40 {
                s.pages[2].name.push('!');
                r.sync(&s);
            }
            r.update(&s, start + Duration::from_secs(t), [Some(cpu), None]);
            assert_eq!(
                r.winner(&s),
                if (20..53).contains(&t) { 3 } else { 0 },
                "at {t}"
            );
        }
    }
    #[test]
    fn gap_invalid_sensor_or_changed_rule_resets_only_affected_timers() {
        let mut s = starter();
        let mut r = Switch::default();
        let t = Instant::now();
        let high = [Some(70.), Some(91.)];
        for n in 0..=10 {
            if n == 7 {
                s.rules[0].enter = 61;
            }
            r.update(&s, t + Duration::from_secs(n), high);
        }
        assert_eq!(r.winner(&s), 2);
        r.update(&s, t + Duration::from_secs(11), [Some(70.), None]);
        assert_eq!(r.winner(&s), 0);
        r.update(&s, t + Duration::from_secs(22), high);
        assert_eq!(r.winner(&s), 0);
        for n in 23..=32 {
            r.update(&s, t + Duration::from_secs(n), high);
        }
        assert_eq!(r.winner(&s), 1);
        r.update(&s, t + Duration::from_secs(33), [None, Some(90.)]);
        assert_eq!(r.winner(&s), 2);
        r.update(&s, t + Duration::from_secs(34), [None, None]);
        assert_eq!(r.winner(&s), 0);
    }
    #[test]
    fn priority_any_and_unassigned_pages() {
        let mut s = starter();
        s.rules[0].on = 0;
        s.pages[0].any = true;
        let mut r = Switch::default();
        r.update(&s, Instant::now(), [Some(50.), Some(20.)]);
        assert_eq!(r.winner(&s), 1);
        s.pages.swap(0, 2);
        assert_eq!(r.winner(&s), 3);
        s.pages[0].rules.clear();
        assert_eq!(r.winner(&s), 1);
        s.pages[2].rules.clear();
        assert_eq!(r.winner(&s), 0);
    }
    #[test]
    fn old_layout_round_trip_and_bad_references() {
        let mut t: Theme = serde_json::from_str(r#"{"name":"Legacy","widgets":[]}"#).unwrap();
        assert!(t.smart.is_none());
        assert!(!serde_json::to_string(&t).unwrap().contains("smart"));
        let mut s = starter();
        assert!(s.valid());
        s.pages[0].rules.push(1234);
        assert!(!s.valid());
        s.pages[0].rules.pop();
        s.rules[0].exit = s.rules[0].enter;
        assert!(!s.valid());
        t.smart = Some(Box::new(starter()));
        let copy: Theme = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(copy.smart.unwrap().pages.len(), 3);
    }
}
