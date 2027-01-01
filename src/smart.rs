//! Smart layouts keep the legacy root widgets as Home. Timers live only
//! in Switch, never in JSON. One shared condition can drive several pages.
//! Conditions cover load thresholds, CPU 60s average (usage log), time
//! windows, the foreground application and AC/battery power state.
use super::{Theme, Widget};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Metric {
    Cpu,
    Gpu,
    CpuAvg60,
    /// Local-time hour window `[from, to)`; wraps midnight when from > to.
    TimeWindow { from: u8, to: u8 },
    /// Foreground application executable name (case-insensitive substring).
    ForegroundApp { process: String },
    /// AC adapter connected.
    AcPower,
    /// Running on battery (AC offline, battery present).
    Battery,
}

impl Metric {
    pub fn short_label(&self) -> &'static str {
        match self {
            Self::Cpu => "CPU load",
            Self::Gpu => "GPU load",
            Self::CpuAvg60 => "CPU avg 60s",
            Self::TimeWindow { .. } => "Time window",
            Self::ForegroundApp { .. } => "Foreground app",
            Self::AcPower => "AC power",
            Self::Battery => "Battery",
        }
    }
    /// Numeric threshold metrics use enter/exit percentages; the rest are
    /// boolean-style conditions (value 100 = true, 0 = false).
    pub fn is_numeric(&self) -> bool {
        matches!(self, Self::Cpu | Self::Gpu | Self::CpuAvg60)
    }
    pub fn is_valid(&self) -> bool {
        match self {
            Self::TimeWindow { from, to } => *from <= 23 && *to <= 23 && from != to,
            Self::ForegroundApp { process } => process.len() <= 128,
            _ => true,
        }
    }
    /// Default metric used when switching a rule to another kind.
    pub fn default_of_kind(kind: usize) -> Self {
        match kind {
            0 => Self::Cpu,
            1 => Self::Gpu,
            2 => Self::CpuAvg60,
            3 => Self::TimeWindow { from: 22, to: 6 },
            4 => Self::ForegroundApp {
                process: "game".into(),
            },
            5 => Self::AcPower,
            _ => Self::Battery,
        }
    }
    pub fn kind_index(&self) -> usize {
        match self {
            Self::Cpu => 0,
            Self::Gpu => 1,
            Self::CpuAvg60 => 2,
            Self::TimeWindow { .. } => 3,
            Self::ForegroundApp { .. } => 4,
            Self::AcPower => 5,
            Self::Battery => 6,
        }
    }
    pub const KINDS: usize = 7;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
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
        let (enter, exit, on, off) = match metric {
            Metric::Cpu => (50, 35, 10, 20),
            Metric::Gpu => (80, 60, 10, 20),
            Metric::CpuAvg60 => (50, 35, 10, 20),
            Metric::TimeWindow { .. } => (100, 0, 0, 0),
            Metric::ForegroundApp { .. } => (100, 0, 2, 5),
            Metric::AcPower | Metric::Battery => (100, 0, 2, 5),
        };
        Self {
            id,
            metric,
            enter,
            exit,
            on,
            off,
        }
    }
    /// Hysteresis-safe suggestion: leave a healthy gap below `enter`.
    pub fn suggest_exit(enter: u8) -> u8 {
        if enter <= 1 {
            return 0;
        }
        let gap = (enter / 5).max(5).min(enter);
        enter.saturating_sub(gap)
    }
    /// Keep hysteresis valid after the user edits enter/exit.
    pub fn normalize(&mut self) {
        if !self.metric.is_numeric() {
            self.enter = 100;
            self.exit = 0;
        } else {
            self.enter = self.enter.clamp(1, 100);
            if self.exit >= self.enter {
                self.exit = Self::suggest_exit(self.enter);
            }
        }
    }
    pub fn summary(&self) -> String {
        match &self.metric {
            Metric::Cpu | Metric::Gpu | Metric::CpuAvg60 => format!(
                "{} ≥ {}% for {}s / ≤ {}% for {}s",
                self.metric.short_label(),
                self.enter,
                self.on,
                self.exit,
                self.off
            ),
            Metric::TimeWindow { from, to } => {
                if from > to {
                    format!("Time {from:02}:00–{to:02}:00 (overnight)")
                } else {
                    format!("Time {from:02}:00–{to:02}:00")
                }
            }
            Metric::ForegroundApp { process } => {
                let p = if process.trim().is_empty() {
                    "…"
                } else {
                    process.as_str()
                };
                format!("App contains “{p}”")
            }
            Metric::AcPower => "AC power".into(),
            Metric::Battery => "On battery".into(),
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
            && self.rules.iter().all(|r| {
                r.id != 0
                    && ids.insert(r.id)
                    && r.exit < r.enter
                    && r.enter <= 100
                    && r.metric.is_valid()
            })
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

/// All condition inputs share one context per sample/tick.
#[derive(Clone, Debug)]
pub struct Context {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub cpu_avg60: Option<f64>,
    pub foreground: Option<String>,
    pub ac_power: Option<bool>,
    pub on_battery: Option<bool>,
    pub hour: u8,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            cpu: None,
            gpu: None,
            cpu_avg60: None,
            foreground: None,
            ac_power: None,
            on_battery: None,
            hour: 0,
        }
    }
}

impl Context {
    #[cfg(test)]
    pub fn loads(cpu: Option<f64>, gpu: Option<f64>) -> Self {
        Self {
            cpu,
            gpu,
            ..Default::default()
        }
    }
    pub fn live(sample: &crate::sensors::SysSample) -> Self {
        use chrono::Timelike;
        let loads = sample.smart_loads();
        let avg = if sample.alive {
            let st = crate::usagelog::history_stats(crate::usagelog::HistoryMetric::CpuLoad, 1);
            (st.count > 0).then_some(st.avg)
        } else {
            None
        };
        let now = chrono::Local::now();
        let p = crate::sysctx::power();
        Self {
            cpu: loads[0],
            gpu: loads[1],
            cpu_avg60: avg,
            foreground: crate::sysctx::foreground_process(),
            ac_power: p.map(|x| x.ac),
            on_battery: p.map(|x| x.on_battery),
            hour: now.hour() as u8,
        }
    }
    /// Condition input value: numeric percent or 100/0 for boolean-style
    /// conditions. None = unavailable (resets that rule's timer).
    pub fn value(&self, m: &Metric) -> Option<f64> {
        match m {
            Metric::Cpu => self.cpu,
            Metric::Gpu => self.gpu,
            Metric::CpuAvg60 => self.cpu_avg60,
            Metric::TimeWindow { from, to } => {
                let h = self.hour.min(23);
                let inside = if from <= to {
                    h >= *from && h < *to
                } else {
                    h >= *from || h < *to
                };
                Some(if inside { 100.0 } else { 0.0 })
            }
            Metric::ForegroundApp { process } => {
                let pat = process.trim().to_lowercase();
                if pat.is_empty() {
                    return None;
                }
                self.foreground
                    .as_ref()
                    .map(|f| if f.to_lowercase().contains(&pat) { 100.0 } else { 0.0 })
            }
            Metric::AcPower => self.ac_power.map(|b| if b { 100.0 } else { 0.0 }),
            Metric::Battery => self.on_battery.map(|b| if b { 100.0 } else { 0.0 }),
        }
    }
}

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
            let rule = self.rule.clone();
            *self = Self::new(rule);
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
        let current: BTreeMap<_, _> = s.rules.iter().map(|r| (r.id, r.clone())).collect();
        self.states
            .retain(|id, st| current.get(id) == Some(&st.rule));
    }
    pub fn update(&mut self, s: &Smart, now: Instant, ctx: &Context) {
        self.expire(now);
        self.last = Some(now);
        for rule in &s.rules {
            let state = self
                .states
                .entry(rule.id)
                .or_insert_with(|| State::new(rule.clone()));
            if state.rule != *rule {
                *state = State::new(rule.clone());
            }
            state.step(now, ctx.value(&rule.metric));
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
            r.update(
                &s,
                start + Duration::from_secs(t),
                &Context::loads(Some(cpu), Some(gpu)),
            );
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
            r.update(
                &s,
                start + Duration::from_secs(t),
                &Context::loads(Some(cpu), None),
            );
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
        let high = Context::loads(Some(70.), Some(91.));
        for n in 0..=10 {
            if n == 7 {
                s.rules[0].enter = 61;
            }
            r.update(&s, t + Duration::from_secs(n), &high);
        }
        assert_eq!(r.winner(&s), 2);
        r.update(
            &s,
            t + Duration::from_secs(11),
            &Context::loads(Some(70.), None),
        );
        assert_eq!(r.winner(&s), 0);
        r.update(&s, t + Duration::from_secs(22), &high);
        assert_eq!(r.winner(&s), 0);
        for n in 23..=32 {
            r.update(&s, t + Duration::from_secs(n), &high);
        }
        assert_eq!(r.winner(&s), 1);
        r.update(
            &s,
            t + Duration::from_secs(33),
            &Context::loads(None, Some(90.)),
        );
        assert_eq!(r.winner(&s), 2);
        r.update(
            &s,
            t + Duration::from_secs(34),
            &Context::loads(None, None),
        );
        assert_eq!(r.winner(&s), 0);
    }
    #[test]
    fn priority_any_and_unassigned_pages() {
        let mut s = starter();
        s.rules[0].on = 0;
        s.pages[0].any = true;
        let mut r = Switch::default();
        r.update(
            &s,
            Instant::now(),
            &Context::loads(Some(50.), Some(20.)),
        );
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
    #[test]
    fn time_window_wraps_midnight_and_foreground_and_power_conditions() {
        let ctx = Context {
            hour: 23,
            foreground: Some("cyberpunk2077.exe".into()),
            ac_power: Some(false),
            on_battery: Some(true),
            ..Default::default()
        };
        let night = Metric::TimeWindow { from: 22, to: 6 };
        assert_eq!(ctx.value(&night), Some(100.0));
        let day = Metric::TimeWindow { from: 8, to: 18 };
        assert_eq!(ctx.value(&day), Some(0.0));
        let game = Metric::ForegroundApp {
            process: "Cyberpunk".into(),
        };
        assert_eq!(ctx.value(&game), Some(100.0));
        let other = Metric::ForegroundApp {
            process: "notepad".into(),
        };
        assert_eq!(ctx.value(&other), Some(0.0));
        assert_eq!(ctx.value(&Metric::AcPower), Some(0.0));
        assert_eq!(ctx.value(&Metric::Battery), Some(100.0));
        assert_eq!(ctx.value(&Metric::CpuAvg60), None);
        let mut s = Smart {
            version: 1,
            home: "Home".into(),
            rules: vec![Rule::new(1, night)],
            pages: vec![],
        };
        assert!(s.valid());
        s.add("Night".into(), vec![], vec![1]);
        let mut sw = Switch::default();
        let t = Instant::now();
        sw.update(&s, t, &ctx);
        assert_eq!(sw.winner(&s), 1);
    }
    #[test]
    fn core_rule_serde_stays_backwards_compatible() {
        let r: Rule =
            serde_json::from_str(r#"{"id":1,"metric":"Cpu","enter":50,"exit":35,"on":10,"off":20}"#)
                .unwrap();
        assert_eq!(r.metric, Metric::Cpu);
        let rule = Rule::new(2, Metric::TimeWindow { from: 22, to: 6 });
        let round: Rule = serde_json::from_str(&serde_json::to_string(&rule).unwrap()).unwrap();
        assert_eq!(round, rule);
    }
    #[test]
    fn hysteresis_suggestion_keeps_exit_below_enter() {
        for enter in 1u8..=100 {
            let exit = Rule::suggest_exit(enter);
            assert!(exit < enter, "enter={enter} exit={exit}");
        }
        let mut rule = Rule::new(1, Metric::Cpu);
        rule.enter = 40;
        rule.exit = 50;
        rule.normalize();
        assert!(rule.exit < rule.enter);
        let mut bool_rule = Rule::new(2, Metric::AcPower);
        bool_rule.enter = 5;
        bool_rule.normalize();
        assert_eq!((bool_rule.enter, bool_rule.exit), (100, 0));
    }
    #[test]
    fn cpu_avg60_uses_supplied_context_value() {
        let mut s = Smart {
            version: 1,
            home: "Home".into(),
            rules: vec![Rule::new(1, Metric::CpuAvg60)],
            pages: vec![],
        };
        s.rules[0].on = 0;
        s.add("Busy".into(), vec![], vec![1]);
        let mut sw = Switch::default();
        let t = Instant::now();
        let ctx = Context {
            cpu_avg60: Some(55.0),
            ..Default::default()
        };
        sw.update(&s, t, &ctx);
        assert_eq!(sw.winner(&s), 1);
        let ctx = Context {
            cpu_avg60: None,
            ..Default::default()
        };
        sw.update(&s, t + Duration::from_secs(1), &ctx);
        assert_eq!(sw.winner(&s), 0);
    }
}
