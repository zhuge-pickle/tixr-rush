use crate::{
    browser::Browser,
    clock::{self, Clock},
    config::{self, Config},
};
use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{self, IsTerminal, Write},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub type Shared = Arc<Mutex<State>>;
#[derive(Clone, Serialize)]
pub struct State {
    #[serde(skip)]
    pub target_id: String,
    #[serde(skip)]
    pub monitor_health: bool,
    #[serde(skip)]
    pub checkout_started: bool,
    pub window_status: String,
    pub window_checked_ms: f64,
    pub login_status: String,
    pub login_checked_ms: f64,
    pub phase: String,
    pub message: String,
    pub clock: Clock,
    pub target_ms: f64,
    pub event_url: String,
    pub config_path: String,
    pub page: Value,
    pub armed: bool,
    pub paused: bool,
    pub reload: bool,
    pub auto_pay: bool,
    pub selected: Vec<String>,
    pub plan: Vec<String>,
    pub preset: String,
    pub settings: config::Settings,
    pub settings_revision: u64,
    pub settings_locked: bool,
    pub history: Vec<String>,
}
impl State {
    pub fn new(cfg: &Config) -> Self {
        Self {
            target_id: String::new(),
            monitor_health: false,
            checkout_started: false,
            window_status: "checking".into(),
            window_checked_ms: 0.0,
            login_status: "checking".into(),
            login_checked_ms: 0.0,
            phase: "starting".into(),
            message: "Chrome 연결 중".into(),
            clock: Clock::default(),
            target_ms: clock::target(&cfg.target_time, 0.0).unwrap_or(0.0),
            event_url: cfg.event_url.clone(),
            config_path: String::new(),
            page: json!({}),
            armed: false,
            paused: false,
            reload: false,
            auto_pay: false,
            selected: vec![],
            plan: cfg.plan(),
            preset: cfg.preset.clone(),
            settings: cfg.settings(),
            settings_revision: 0,
            settings_locked: false,
            history: vec![],
        }
    }
}
pub fn status(shared: &Shared, phase: &str, message: impl Into<String>) {
    let message = message.into();
    let mut state = shared.lock().unwrap();
    if state.phase == phase && state.message == message {
        return;
    }
    state.phase = phase.into();
    state.message = message.clone();
    let line = format!(
        "[{}] {}",
        chrono::Utc::now()
            .with_timezone(&chrono::FixedOffset::east_opt(32400).unwrap())
            .format("%H:%M:%S"),
        message
    );
    println!("{line}");
    state.history.push(line.clone());
    if state.history.len() > 60 {
        state.history.remove(0);
    }
    let dir = config::log_dir();
    if config::private_dir(&dir).is_ok() {
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) =
            options.open(dir.join(format!("{}.log", chrono::Local::now().format("%Y%m%d"))))
        {
            let _ = writeln!(file, "{line}");
        }
    }
}
pub fn alert() {
    print!("\x07");
    let _ = io::stdout().flush();
}

pub struct Engine {
    pub browser: Browser,
    cfg: Config,
    shared: Shared,
    done: HashSet<String>,
    in_builder: bool,
    started: Option<Instant>,
    progress: Instant,
    last_reload: Instant,
    last_advance: Instant,
    reloads: usize,
    irreversible: bool,
}
impl Engine {
    pub fn update_settings(
        &mut self,
        settings: config::Settings,
        path: &std::path::Path,
    ) -> Result<()> {
        if self.shared.lock().unwrap().armed || self.in_builder || self.irreversible {
            bail!(
                "예약·주문 진행 중에는 설정을 변경할 수 없습니다. 예약을 중지하세요. 장바구니 선택을 시작했다면 상태를 확인한 뒤 앱을 다시 실행하세요."
            );
        }
        let cfg = self.cfg.with_settings(settings)?;
        let target_ms = clock::target(
            &cfg.target_time,
            self.shared.lock().unwrap().clock.offset_ms,
        )?;
        let browser = if cfg.event_url != self.cfg.event_url {
            Some(Browser::connect(&cfg)?)
        } else {
            None
        };
        config::save(path, &cfg)?;
        if let Some(browser) = browser {
            self.browser = browser;
        }
        {
            let mut state = self.shared.lock().unwrap();
            state.settings = cfg.settings();
            state.settings_revision += 1;
            state.preset = cfg.preset.clone();
            state.plan = cfg.plan();
            state.target_ms = target_ms;
            state.event_url = cfg.event_url.clone();
        }
        self.cfg = cfg;
        status(
            &self.shared,
            "idle",
            "설정 저장 완료 · 다음 예약에 적용됩니다",
        );
        Ok(())
    }
    pub fn new(cfg: Config, shared: Shared) -> Result<Self> {
        let browser = Browser::connect(&cfg)?;
        let engine = Self {
            browser,
            cfg,
            shared,
            done: HashSet::new(),
            in_builder: false,
            started: None,
            progress: Instant::now(),
            last_reload: Instant::now() - Duration::from_secs(60),
            last_advance: Instant::now() - Duration::from_secs(60),
            reloads: 0,
            irreversible: false,
        };
        status(
            &engine.shared,
            "idle",
            "준비됨 · 예약 버튼을 눌러야 시작합니다",
        );
        Ok(engine)
    }
    pub fn open_new_window(&mut self) -> Result<()> {
        let replacement = Browser::new_event_window(&self.cfg)?;
        if self.in_builder || self.irreversible {
            self.stop();
        }
        self.browser = replacement;
        let mut state = self.shared.lock().unwrap();
        state.target_id = self.browser.id.clone();
        state.window_checked_ms = 0.0;
        state.login_checked_ms = 0.0;
        state.login_status = "checking".into();
        state.window_status = "checking".into();
        state.page = json!({});
        let armed = state.armed;
        drop(state);
        let (phase, message) = if self.in_builder || self.irreversible {
            (
                "manual",
                "새 창 연결됨 · 기존 장바구니와 주문을 직접 확인하세요",
            )
        } else if armed {
            ("armed", "새 창 연결됨 · 예약 대기 중")
        } else {
            (
                "idle",
                "새 창 연결됨 · 예약을 시작하려면 예약 버튼을 누르세요",
            )
        };
        status(&self.shared, phase, message);
        Ok(())
    }
    pub fn arm(&mut self, target: Option<String>, reload: bool, auto_pay: bool) -> Result<()> {
        if self.shared.lock().unwrap().armed {
            bail!("이미 예약 또는 진행 중입니다");
        }
        if self.irreversible || self.in_builder {
            bail!(
                "이미 주문 단계를 진행했습니다. 브라우저에서 장바구니·주문 상태를 확인한 후 앱을 다시 실행하세요."
            );
        }
        self.cfg.require_attendee()?;
        if let Some(target) = target {
            self.cfg.target_time = target;
        }
        let mut state = self.shared.lock().unwrap();
        if state.clock.synced_at_ms == 0.0 {
            bail!("시계 동기화를 기다려 주세요");
        }
        let target = clock::target(&self.cfg.target_time, state.clock.offset_ms)?;
        if clock::now_ms() + state.clock.offset_ms - target > self.cfg.max_total_seconds * 1000.0 {
            bail!("판매 시각이 지났습니다. 예약 시각을 확인하세요.");
        }
        state.target_ms = target;
        state.armed = true;
        state.settings_locked = true;
        state.paused = false;
        state.reload = reload;
        state.auto_pay = auto_pay;
        drop(state);
        self.done.clear();
        self.started = None;
        self.reloads = 0;
        status(
            &self.shared,
            "armed",
            if auto_pay {
                "예약됨 · 최종 결제 자동 실행 켜짐"
            } else {
                "예약됨 · 결제 직전 정지"
            },
        );
        Ok(())
    }
    pub fn stop(&mut self) {
        let mut state = self.shared.lock().unwrap();
        state.settings_locked = self.in_builder || self.irreversible;
        state.armed = false;
        state.paused = false;
        drop(state);
        status(
            &self.shared,
            "stopped",
            "중지됨 · Chrome과 장바구니는 유지됩니다",
        );
    }
    pub fn resume(&mut self) -> Result<()> {
        let snapshot = self.snapshot()?;
        if ["captcha", "queue"].contains(&snapshot["state"].as_str().unwrap_or("")) {
            bail!("아직 캡차 또는 대기열입니다. 화면에서 해결한 뒤 재개하세요.");
        }
        let mut state = self.shared.lock().unwrap();
        if !state.armed || !state.paused {
            bail!("일시 정지 상태가 아닙니다");
        }
        state.paused = false;
        drop(state);
        self.progress = Instant::now();
        status(
            &self.shared,
            if self.in_builder {
                "building"
            } else {
                "opening"
            },
            "사용자 요청으로 재개",
        );
        Ok(())
    }
    fn pause(&mut self, phase: &str, message: &str) {
        self.shared.lock().unwrap().paused = true;
        status(&self.shared, phase, message);
        alert();
        let _ = self.browser.front();
    }
    pub fn snapshot(&mut self) -> Result<Value> {
        self.browser
            .invoke("snapshot", serde_json::to_value(&self.cfg.text)?)
    }
    fn action(&mut self, arguments: Value) -> Result<bool> {
        let response = self.browser.invoke("action", arguments)?;
        Ok(response["acted"] == true)
    }
    fn wanted(&self) -> Vec<(&'static str, String, usize)> {
        let mut items = vec![(
            "Standard Admission",
            self.cfg.text.badge.clone(),
            self.cfg.items.badge_qty,
        )];
        if self.cfg.items.main_event {
            items.push(("Main Event", self.cfg.text.main_event.clone(), 1));
        }
        if self.cfg.items.premium_upgrade {
            items.push(("Premium Upgrade", self.cfg.text.premium.clone(), 1));
        }
        items
    }
    pub fn tick(&mut self) -> Result<()> {
        self.browser.follow_new_tab()?;
        self.shared.lock().unwrap().target_id = self.browser.id.clone();
        let snapshot = self.snapshot()?;
        self.shared.lock().unwrap().page = snapshot.clone();
        let state = self.shared.lock().unwrap().clone();
        if self.irreversible && state.phase == "submitted" && snapshot["confirmed"] == true {
            status(
                &self.shared,
                "complete",
                "주문 완료 화면 확인됨 · Wallet에서 주문 내용을 확인하세요",
            );
        }
        if !state.armed || state.paused {
            return Ok(());
        }
        match snapshot["state"].as_str().unwrap_or("") {
            "captcha" => {
                self.pause(
                    "captcha",
                    "사람 확인이 필요합니다. 직접 해결 후 재개 버튼을 누르세요.",
                );
                return Ok(());
            }
            "queue" => {
                self.pause("queue", "대기열입니다. 새로고침 없이 기다린 뒤 재개하세요.");
                return Ok(());
            }
            _ => {}
        }
        let local_now = clock::now_ms();
        if state.monitor_health
            && (state.window_status != "open"
                || state.login_status != "signed_in"
                || local_now - state.window_checked_ms > 3500.0
                || local_now - state.login_checked_ms > 75_000.0)
        {
            return Ok(());
        }
        let now = local_now + state.clock.offset_ms;
        if now
            < state.target_ms
                - (if state.reload {
                    self.cfg.lead_seconds * 1000.0
                } else {
                    0.0
                })
        {
            return Ok(());
        }
        if self.started.is_none() {
            self.started = Some(Instant::now());
            self.progress = Instant::now();
        }
        if self.started.unwrap().elapsed().as_secs_f64() > self.cfg.max_total_seconds {
            self.stop();
            status(
                &self.shared,
                "stopped",
                "시간 제한 도달 · 수동으로 진행하세요",
            );
            return Ok(());
        }
        if snapshot["state"] == "addon" {
            if now < state.target_ms {
                return Ok(());
            }
            if !self.cfg.items.skip_other_addons {
                self.pause("manual", "애드온 선택 화면입니다. 직접 선택 후 재개하세요.");
                return Ok(());
            }
            if self.last_advance.elapsed() < Duration::from_secs(1) {
                return Ok(());
            }
            let pending: Vec<_> = self
                .wanted()
                .into_iter()
                .filter(|(key, _, _)| !self.done.contains(*key))
                .map(|(_, pattern, _)| pattern)
                .collect();
            if self.action(json!({"kind":"skip_addon", "pending":pending}))? {
                self.last_advance = Instant::now();
                status(
                    &self.shared,
                    "building",
                    "선택하지 않은 애드온을 건너뛰었습니다",
                );
            } else {
                self.pause(
                    "manual",
                    "애드온 거절 버튼 또는 구매할 항목을 확인한 뒤 재개하세요.",
                );
            }
            return Ok(());
        }
        if snapshot["state"] == "final" {
            let missing: Vec<_> = self
                .wanted()
                .iter()
                .filter(|(key, _, _)| !self.done.contains(*key))
                .map(|(key, _, _)| *key)
                .collect();
            let _ = self.browser.screenshot("final");
            if state.auto_pay && missing.is_empty() {
                self.irreversible = true;
                let clicked = self
                    .browser
                    .invoke("finalClick", json!({}))?
                    .as_bool()
                    .unwrap_or(false);
                self.shared.lock().unwrap().armed = false;
                status(
                    &self.shared,
                    "submitted",
                    if clicked {
                        "결제 버튼 클릭됨 · 주문 성공 여부는 화면에서 확인하세요"
                    } else {
                        "결제 버튼이 바뀌었습니다. 직접 확인하세요"
                    },
                );
            } else {
                self.shared.lock().unwrap().armed = false;
                status(
                    &self.shared,
                    "ready_to_pay",
                    if missing.is_empty() {
                        "결제 직전 · 구성과 금액을 확인하고 직접 결제하세요".into()
                    } else {
                        format!(
                            "결제 직전 · 선택 확인 필요: {}. 직접 확인하세요",
                            missing.join(", ")
                        )
                    },
                );
            }
            alert();
            let _ = self.browser.front();
            return Ok(());
        }
        if !self.in_builder {
            // Collection pages already display the badge; do not click their heading.
            if snapshot["badge"]["found"] == true
                && snapshot["badge"]["soon"] != true
                && now >= state.target_ms
            {
                self.in_builder = true;
                self.shared.lock().unwrap().checkout_started = true;
                self.progress = Instant::now();
                status(
                    &self.shared,
                    "building",
                    "1. Standard Admission부터 순서대로 선택합니다",
                );
            } else if snapshot["experience"]["found"] == true
                && snapshot["experience"]["soon"] != true
                && snapshot["badge"]["found"] != true
                && now >= state.target_ms
            {
                if self
                    .action(json!({"kind":"experience","pattern":self.cfg.text.experience_card}))?
                {
                    self.progress = Instant::now();
                    status(&self.shared, "opening", "Build Your Experience 진입");
                }
                return Ok(());
            } else {
                if state.reload
                    && self.last_reload.elapsed().as_secs_f64() >= self.cfg.reload_interval
                {
                    if self.reloads >= self.cfg.max_reloads {
                        self.stop();
                        status(&self.shared, "stopped", "새로고침 횟수 제한 도달");
                        return Ok(());
                    }
                    self.browser.reload()?;
                    self.last_reload = Instant::now();
                    self.reloads += 1;
                    status(
                        &self.shared,
                        "opening",
                        format!("판매 대기 · 자동 새로고침 {}회", self.reloads),
                    );
                } else if !state.reload {
                    status(
                        &self.shared,
                        "opening",
                        "판매 시각입니다. 예매 탭에서 F5를 눌러 주세요. 열림은 자동 감지합니다.",
                    );
                }
                return Ok(());
            }
        }
        if self.action(json!({"kind":"fill","attendee":self.cfg.attendee}))? {
            self.progress = Instant::now();
            return Ok(());
        }
        let wanted = self.wanted();
        // Never skip a missing prerequisite to select an item further down the page.
        if let Some((key, pattern, qty)) =
            wanted.iter().find(|(key, _, _)| !self.done.contains(*key))
        {
            let others: Vec<_> = wanted
                .iter()
                .filter(|(other, _, _)| other != key)
                .map(|(_, pattern, _)| pattern)
                .collect();
            if self.action(json!({"kind":"item","pattern":pattern,"others":others,"qty":qty}))? {
                self.done.insert((*key).into());
                self.progress = Instant::now();
                self.shared.lock().unwrap().selected = wanted
                    .iter()
                    .filter(|(k, _, _)| self.done.contains(*k))
                    .map(|(k, _, _)| k.to_string())
                    .collect();
                status(&self.shared, "building", format!("선택 완료: {key}"));
                return Ok(());
            }
        }
        if self.cfg.items.accept_terms && self.action(json!({"kind":"terms"}))? {
            self.progress = Instant::now();
            return Ok(());
        }
        if self.last_advance.elapsed() >= Duration::from_secs(1)
            && self.action(json!({"kind":"advance"}))?
        {
            self.progress = Instant::now();
            self.last_advance = Instant::now();
            status(&self.shared, "building", "다음 주문 단계로 이동");
            return Ok(());
        }
        if self.progress.elapsed().as_secs_f64() > self.cfg.step_timeout {
            let _ = self.browser.screenshot("stuck");
            self.pause(
                "manual",
                "자동 진행이 멈췄습니다. 선행 티켓·화면 내용을 확인하고 직접 진행한 뒤 재개하세요.",
            );
        }
        Ok(())
    }
}
pub fn dry_run(cfg: &Config) -> Result<()> {
    let clock = clock::sync();
    println!(
        "시계: {} / 보정 {:.3}초 / Tixr Date {:?}ms (해상도 ±0.5초)",
        clock.source,
        clock.offset_ms / 1000.0,
        clock.server_offset_ms
    );
    let mut browser = Browser::connect(cfg)?;
    thread::sleep(Duration::from_millis(1500));
    let snapshot = browser.invoke("snapshot", serde_json::to_value(&cfg.text)?)?;
    println!("{}", serde_json::to_string_pretty(&snapshot)?);
    if let Ok(path) = browser.screenshot("dryrun") {
        println!("스크린샷: {}", path.display());
    }
    println!("DRY-RUN 완료 · 클릭/구매 없음 · Chrome 유지");
    Ok(())
}
pub fn cli(cfg: Config, reload: bool, auto_pay: bool) -> Result<()> {
    let shared = Arc::new(Mutex::new(State::new(&cfg)));
    shared.lock().unwrap().clock = clock::sync();
    let mut engine = Engine::new(cfg, shared.clone())?;
    engine.arm(None, reload, auto_pay)?;
    while shared.lock().unwrap().armed {
        engine.tick()?;
        if shared.lock().unwrap().paused {
            if !io::stdin().is_terminal() {
                bail!("수동 조치가 필요합니다. 제어창에서 다시 실행하세요.");
            }
            println!("직접 해결 후 Enter / 종료 Ctrl+C");
            let mut answer = String::new();
            if io::stdin().read_line(&mut answer)? == 0 {
                break;
            }
            if let Err(error) = engine.resume() {
                eprintln!("{error}");
            }
        }
        thread::sleep(Duration::from_millis(350));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture_engine(html: &str) -> (Engine, crate::browser::testing::ChromeGuard) {
        let (browser, guard) = crate::browser::testing::fixture(html).unwrap();
        let mut cfg = Config {
            target_time: "+0".into(),
            step_timeout: 2.0,
            ..Config::default()
        };
        for (key, _) in config::REQUIRED {
            cfg.attendee.insert(key.into(), "Test".into());
        }
        cfg.attendee
            .insert("email".into(), "test@example.invalid".into());
        let shared = Arc::new(Mutex::new(State::new(&cfg)));
        shared.lock().unwrap().clock = Clock {
            synced_at_ms: clock::now_ms(),
            source: "test".into(),
            ..Clock::default()
        };
        let engine = Engine {
            browser,
            cfg,
            shared,
            done: HashSet::new(),
            in_builder: false,
            started: None,
            progress: Instant::now(),
            last_reload: Instant::now() - Duration::from_secs(60),
            last_advance: Instant::now() - Duration::from_secs(60),
            reloads: 0,
            irreversible: false,
        };
        (engine, guard)
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn addon_decline_precedes_checkout_and_skips_only_unwanted_offers() {
        let html = r#"<button onclick='window.wrong=true'>Pay now</button>
            <div role='dialog'><h2>Add-ons</h2><p>Booster box</p>
            <button onclick='window.wrong=true'>Add to cart &amp; proceed</button>
            <button onclick='this.parentElement.remove();window.skipped=true'>No Thanks</button></div>"#;
        let (mut engine, _guard) = fixture_engine(html);
        engine.arm(None, false, true).unwrap();
        assert_eq!(engine.snapshot().unwrap()["state"], "addon");
        assert_ne!(
            engine.browser.invoke("finalClick", json!({})).unwrap(),
            true
        );
        engine.tick().unwrap();
        assert_eq!(engine.browser.eval("window.skipped").unwrap(), true);
        assert_ne!(engine.browser.eval("window.wrong").unwrap(), true);
        for (skip, offer) in [(false, "Booster box"), (true, "Premium Upgrade")] {
            let (mut engine, _guard) = fixture_engine(&html.replace("Booster box", offer));
            engine.cfg.items.skip_other_addons = skip;
            engine.arm(None, false, false).unwrap();
            engine.tick().unwrap();
            assert!(engine.shared.lock().unwrap().paused);
            assert_ne!(
                engine
                    .browser
                    .eval("window.skipped || window.wrong")
                    .unwrap(),
                true
            );
        }
    }

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn dashboard_settings_save_atomically_and_lock_during_checkout() {
        let (mut engine, _guard) = fixture_engine(include_str!("../tests/checkout.html"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut settings = engine.cfg.settings();
        settings.main_event = false;
        settings.premium_upgrade = false;
        settings
            .attendee
            .insert("first_name".into(), "Updated".into());
        engine.update_settings(settings.clone(), &path).unwrap();
        assert_eq!(
            config::load(&path).unwrap().plan(),
            vec!["Standard Admission"]
        );
        assert_eq!(engine.cfg.attendee["first_name"], "Updated");
        assert_eq!(
            engine.shared.lock().unwrap().plan,
            vec!["Standard Admission"]
        );
        assert_eq!(engine.shared.lock().unwrap().settings_revision, 1);
        let saved = std::fs::read(&path).unwrap();
        settings.standard = false;
        assert!(engine.update_settings(settings.clone(), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        settings.standard = true;
        engine.arm(None, false, false).unwrap();
        assert!(engine.shared.lock().unwrap().settings_locked);
        assert!(engine.update_settings(settings.clone(), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        engine.stop();
        assert!(!engine.shared.lock().unwrap().settings_locked);
        settings.premium_upgrade = true;
        engine.update_settings(settings.clone(), &path).unwrap();
        assert_eq!(
            config::load(&path).unwrap().purchase,
            Some(config::Purchase::StandardPremium)
        );
        engine.in_builder = true;
        assert!(engine.update_settings(settings, &path).is_err());
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn purchase_modes_only_add_selected_items() {
        for (purchase, count) in [
            (config::Purchase::Standard, 1),
            (config::Purchase::StandardMain, 2),
            (config::Purchase::StandardPremium, 2),
            (config::Purchase::All, 3),
        ] {
            let html = include_str!("../tests/checkout.html")
                .replace("changes.length===3", &format!("changes.length==={count}"));
            let (mut engine, _guard) = fixture_engine(&html);
            engine.cfg.purchase = Some(purchase);
            engine.cfg.apply_purchase();
            let expected = engine.cfg.plan();
            assert_eq!(State::new(&engine.cfg).plan, expected);
            engine.arm(None, false, false).unwrap();
            for _ in 0..30 {
                engine.tick().unwrap();
                if !engine.shared.lock().unwrap().armed {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            assert_eq!(engine.shared.lock().unwrap().phase, "ready_to_pay");
            assert_eq!(
                engine.browser.eval("window.changes").unwrap(),
                json!(expected)
            );
            assert_eq!(engine.browser.eval("window.paid").unwrap(), 0);
        }
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn checkout_respects_prerequisites_and_stops_before_pay() {
        let (mut engine, _guard) = fixture_engine(include_str!("../tests/checkout.html"));
        engine.arm(None, false, false).unwrap();
        assert!(engine.arm(None, false, false).is_err());
        for _ in 0..30 {
            engine.tick().unwrap();
            if !engine.shared.lock().unwrap().armed {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.shared.lock().unwrap().phase, "ready_to_pay");
        assert_eq!(
            engine.browser.eval("window.changes").unwrap(),
            json!(["Standard Admission", "Main Event", "Premium Upgrade"])
        );
        assert_eq!(engine.browser.eval("window.paid").unwrap(), 0);
        assert_eq!(engine.reloads, 0);
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn explicit_auto_pay_submits_once_and_cannot_rearm() {
        let (mut engine, _guard) = fixture_engine(include_str!("../tests/checkout.html"));
        engine.arm(None, false, true).unwrap();
        for _ in 0..30 {
            engine.tick().unwrap();
            if !engine.shared.lock().unwrap().armed {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(engine.browser.eval("window.paid").unwrap(), 1);
        engine.tick().unwrap();
        assert_eq!(engine.browser.eval("window.paid").unwrap(), 1);
        assert!(engine.arm(None, false, true).is_err());
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn challenges_pause_and_never_click_or_reload() {
        for content in ["Verify you are human", "You are in line. Do not refresh"] {
            let (mut engine, _guard) = fixture_engine(&format!(
                "<html><body>{content}<button onclick='window.clicked=true'>Continue</button></body></html>"
            ));
            engine.arm(None, true, true).unwrap();
            engine.tick().unwrap();
            assert!(engine.shared.lock().unwrap().paused);
            assert_eq!(engine.reloads, 0);
            assert_ne!(engine.browser.eval("window.clicked").unwrap(), true);
            assert!(engine.resume().is_err());
            engine.stop();
            assert!(!engine.shared.lock().unwrap().armed);
        }
    }
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn available_soon_does_not_start_or_reload_by_default() {
        let (mut engine, _guard) = fixture_engine(
            "<html><body><h1>Build Your Experience</h1><div class='item'><span>Available Soon</span><div class='name'>Standard Admission</div></div></body></html>",
        );
        engine.arm(None, false, false).unwrap();
        engine.tick().unwrap();
        engine.tick().unwrap();
        assert!(!engine.in_builder);
        assert_eq!(engine.reloads, 0);
        assert!(engine.done.is_empty());
    }

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn live_style_quantity_picker_does_not_add_twice() {
        let (mut engine, _guard) = fixture_engine(
            r##"<html><body><h1>Build Your Experience</h1><div class="item"><div class="wrapper"><div class="info"><div class="name">Standard Admission</div></div><div class="quantity-picker"><div class="wrapper"><a href="#" action="remove" aria-label="remove" disabled="true"></a><p class="quantity">0</p><a href="#" action="add" aria-label="add" onclick="event.preventDefault();document.querySelector('.quantity').textContent=Number(document.querySelector('.quantity').textContent)+1"></a></div></div></div></div></body></html>"##,
        );
        engine.cfg.items.main_event = false;
        engine.cfg.items.premium_upgrade = false;
        engine.arm(None, false, false).unwrap();
        for _ in 0..5 {
            engine.tick().unwrap();
        }
        assert!(engine.done.contains("Standard Admission"));
        assert_eq!(
            engine
                .browser
                .eval("document.querySelector('.quantity').textContent")
                .unwrap(),
            "1"
        );
    }

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn auto_pay_refuses_unverified_items() {
        let (mut engine, _guard) = fixture_engine(
            "<html><body><button onclick='window.paid=true'>Pay now</button></body></html>",
        );
        engine.arm(None, false, true).unwrap();
        engine.tick().unwrap();
        assert_eq!(engine.shared.lock().unwrap().phase, "ready_to_pay");
        assert_ne!(engine.browser.eval("window.paid").unwrap(), true);
    }

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn attendee_config_replaces_prefill_but_not_card_details() {
        let (mut engine, _guard) = fixture_engine(
            "<html><body><label>First name<input id='name' value='Old name'></label><label>Name on card<input id='card' value='Keep card name'></label></body></html>",
        );
        assert!(
            engine
                .action(json!({"kind":"fill","attendee":engine.cfg.attendee}))
                .unwrap()
        );
        assert_eq!(
            engine
                .browser
                .eval("document.getElementById('name').value")
                .unwrap(),
            "Test"
        );
        assert_eq!(
            engine
                .browser
                .eval("document.getElementById('card').value")
                .unwrap(),
            "Keep card name"
        );
    }

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn prerequisite_note_is_not_the_badge_card() {
        let (mut engine, _guard) = fixture_engine(
            "<html><body><div class='item'><div class='name'>Main Event *Must have Standard Admission to purchase</div><input type='number' value='0'></div></body></html>",
        );
        assert_eq!(engine.snapshot().unwrap()["badge"]["found"], false);
        assert!(!engine.action(json!({"kind":"item","pattern":"standard admission","others":["main event"],"qty":1})).unwrap());
        assert_eq!(
            engine
                .browser
                .eval("document.querySelector('input').value")
                .unwrap(),
            "0"
        );
    }
}
