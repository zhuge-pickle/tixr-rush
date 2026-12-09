use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

pub const TEMPLATE: &str = include_str!("../config.example.yaml");
pub const DEFAULT_PRESET: &str = "riftbound-2027-madrid";

pub const PHILADELPHIA: &str = "riftbound-2027-philadelphia";
pub const PRESET_IDS: [&str; 2] = [DEFAULT_PRESET, PHILADELPHIA];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    event_url: String,
    pub target_time: String,
    text: Text,
}

pub fn preset(id: &str) -> Result<Preset> {
    let data = match id {
        DEFAULT_PRESET => include_str!("../presets/riftbound-2027-madrid.yaml"),
        PHILADELPHIA => include_str!("../presets/riftbound-2027-philadelphia.yaml"),
        _ => bail!("지원하지 않는 프리셋: {id}"),
    };
    Ok(serde_yaml_ng::from_str(data)?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Purchase {
    Standard,
    StandardMain,
    StandardPremium,
    All,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub preset: String,
    pub target_time: String,
    pub standard: bool,
    pub main_event: bool,
    pub premium_upgrade: bool,
    pub badge_qty: usize,
    pub attendee: BTreeMap<String, String>,
    pub accept_terms: bool,
    pub skip_other_addons: bool,
    pub reload_interval: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub preset: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purchase: Option<Purchase>,
    pub event_url: String,
    pub target_time: String,
    pub lead_seconds: f64,
    pub reload_interval: f64,
    pub max_reloads: usize,
    pub step_timeout: f64,
    pub max_total_seconds: f64,
    pub profile_dir: String,
    pub chrome_debug_port: u16,
    pub chrome_path: Option<String>,
    pub chrome_extra_args: Vec<String>,
    pub items: Items,
    pub attendee: BTreeMap<String, String>,
    pub text: Text,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_yaml_ng::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Items {
    pub badge_qty: usize,
    pub main_event: bool,
    pub premium_upgrade: bool,
    pub skip_other_addons: bool,
    pub accept_terms: bool,
}
impl Default for Items {
    fn default() -> Self {
        Self {
            badge_qty: 1,
            main_event: true,
            premium_upgrade: true,
            skip_other_addons: true,
            accept_terms: true,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    pub experience_card: String,
    pub badge: String,
    pub main_event: String,
    pub premium: String,
}
impl Default for Text {
    fn default() -> Self {
        Self {
            experience_card: "build your experience".into(),
            badge: "standard admission".into(),
            main_event: "main event".into(),
            premium: "premium (experience|upgrade)".into(),
        }
    }
}
impl Default for Config {
    fn default() -> Self {
        let preset = preset(DEFAULT_PRESET).expect("valid Madrid preset");
        Self {
            preset: DEFAULT_PRESET.into(),
            purchase: None,
            event_url: preset.event_url,
            target_time: preset.target_time,
            lead_seconds: 2.0,
            reload_interval: 2.0,
            max_reloads: 400,
            step_timeout: 20.0,
            max_total_seconds: 900.0,
            profile_dir: "~/.tixr-rush-profile".into(),
            chrome_debug_port: 9222,
            chrome_path: None,
            chrome_extra_args: vec![],
            items: Items::default(),
            attendee: BTreeMap::new(),
            text: preset.text,
            extra: BTreeMap::new(),
        }
    }
}

pub const REQUIRED: [(&str, &str); 5] = [
    ("first_name", "여권 기준 영문 이름 (First name)"),
    ("last_name", "여권 기준 영문 성 (Last name)"),
    ("email", "티켓 수령 이메일"),
    ("riot_id", "Riot ID (Name#TAG)"),
    (
        "play_riftbound_email",
        "Play Riftbound 이메일 (위 이메일과 같으면 동일)",
    ),
];

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
pub fn expand(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(s)
    }
}
pub fn default_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
        .join("tixr-rush/config.yaml")
}
pub fn log_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state"))
        .join("tixr-rush/logs")
}
pub fn private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
pub fn load(path: &Path) -> Result<Config> {
    let data = std::fs::read_to_string(path).with_context(|| {
        format!(
            "{} 없음. 먼저 tixr-rush --setup 을 실행하세요.",
            path.display()
        )
    })?;
    let mut document: serde_yaml_ng::Mapping =
        serde_yaml_ng::from_str(&data).context("config.yaml 형식 오류")?;
    let id = document
        .get("preset")
        .and_then(|v| v.as_str())
        .unwrap_or(DEFAULT_PRESET);
    // Older versions persisted every Madrid default in the user's file. If only
    // the preset key changes, discard values that still belong to the old event.
    let defaults = preset(id)?;
    if let Some(old) = PRESET_IDS
        .iter()
        .filter(|other| **other != id)
        .map(|other| preset(other))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .find(|p| {
            document
                .get("event_url")
                .and_then(|v| v.as_str())
                .is_some_and(|url| url.split('?').next() == p.event_url.split('?').next())
        })
    {
        document.remove("event_url");
        if document.get("target_time").and_then(|v| v.as_str()) == Some(&old.target_time) {
            document.remove("target_time");
        }
    }
    for (key, value) in [
        ("event_url", defaults.event_url.into()),
        ("target_time", defaults.target_time.into()),
        ("text", serde_yaml_ng::to_value(defaults.text)?),
    ] {
        document.entry(key.into()).or_insert(value);
    }
    let mut cfg: Config = serde_yaml_ng::from_value(document.into())?;
    cfg.apply_purchase();
    cfg.validate()?;
    Ok(cfg)
}
impl Config {
    pub fn apply_purchase(&mut self) {
        if let Some(purchase) = self.purchase {
            self.items.main_event = matches!(purchase, Purchase::StandardMain | Purchase::All);
            self.items.premium_upgrade =
                matches!(purchase, Purchase::StandardPremium | Purchase::All);
        }
    }
    pub fn settings(&self) -> Settings {
        Settings {
            preset: self.preset.clone(),
            target_time: self.target_time.clone(),
            standard: true,
            main_event: self.items.main_event,
            premium_upgrade: self.items.premium_upgrade,
            badge_qty: self.items.badge_qty,
            attendee: self.attendee.clone(),
            accept_terms: self.items.accept_terms,
            skip_other_addons: self.items.skip_other_addons,
            reload_interval: self.reload_interval,
        }
    }
    pub fn with_settings(&self, settings: Settings) -> Result<Self> {
        if !settings.standard {
            bail!("Standard Admission이 필요합니다. 추가 상품도 Standard와 함께 선택하세요.");
        }
        let mut cfg = self.clone();
        if cfg.preset != settings.preset {
            let selected = preset(&settings.preset)?;
            cfg.event_url = selected.event_url;
            cfg.text = selected.text;
            cfg.preset = settings.preset;
        }
        cfg.target_time = settings.target_time;
        cfg.items.badge_qty = settings.badge_qty;
        cfg.items.accept_terms = settings.accept_terms;
        cfg.items.skip_other_addons = settings.skip_other_addons;
        cfg.reload_interval = settings.reload_interval;
        cfg.attendee = settings
            .attendee
            .into_iter()
            .map(|(k, v)| (k, v.trim().to_string()))
            .collect();
        cfg.purchase = Some(match (settings.main_event, settings.premium_upgrade) {
            (false, false) => Purchase::Standard,
            (true, false) => Purchase::StandardMain,
            (false, true) => Purchase::StandardPremium,
            (true, true) => Purchase::All,
        });
        cfg.apply_purchase();
        cfg.validate()?;
        cfg.require_attendee()?;
        Ok(cfg)
    }
    pub fn plan(&self) -> Vec<String> {
        let mut plan = vec!["Standard Admission".into()];
        if self.items.main_event {
            plan.push("Main Event".into());
        }
        if self.items.premium_upgrade {
            plan.push("Premium Upgrade".into());
        }
        plan
    }
    pub fn validate(&self) -> Result<()> {
        if !PRESET_IDS.contains(&self.preset.as_str()) {
            bail!("지원하지 않는 프리셋: {}", self.preset);
        }
        let u = url::Url::parse(&self.event_url)?;
        if u.scheme() != "https" || u.host_str() != Some("www.tixr.com") {
            bail!("event_url은 https://www.tixr.com/ 주소여야 합니다.");
        }
        if !self.reload_interval.is_finite() || self.reload_interval < 1.0 {
            bail!("reload_interval은 최소 1초입니다.");
        }
        if !(1..=20).contains(&self.items.badge_qty) {
            bail!("badge_qty는 1~20이어야 합니다.");
        }
        if !self.step_timeout.is_finite()
            || self.step_timeout <= 0.0
            || !self.max_total_seconds.is_finite()
            || self.max_total_seconds <= 0.0
        {
            bail!("시간 제한은 양수여야 합니다.");
        }
        if !self.lead_seconds.is_finite() || self.lead_seconds < 0.0 || self.chrome_debug_port == 0
        {
            bail!("lead_seconds 또는 chrome_debug_port가 잘못되었습니다.");
        }
        Ok(())
    }
    pub fn missing(&self) -> Vec<&'static str> {
        REQUIRED
            .iter()
            .filter(|(k, _)| self.attendee.get(*k).is_none_or(|v| v.trim().is_empty()))
            .map(|(k, _)| *k)
            .collect()
    }
    pub fn require_attendee(&self) -> Result<()> {
        let missing = self.missing();
        if !missing.is_empty() {
            bail!(
                "참가자 정보 누락: {}. tixr-rush --setup 으로 입력하세요.",
                missing.join(", ")
            );
        }
        Ok(())
    }
}

pub fn save(path: &Path, cfg: &Config) -> Result<()> {
    cfg.validate()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !parent.exists() {
        private_dir(parent)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(serde_yaml_ng::to_string(cfg)?.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Keep each additional event's editable file alongside the default configuration.
pub fn event_config(base: &Path, id: &str) -> Result<PathBuf> {
    let selected = preset(id)?;
    let path = base.with_file_name(format!("{id}.yaml"));
    if path.exists() {
        if load(&path)?.preset != id {
            bail!(
                "{}에 다른 행사가 저장되어 있습니다. --config로 확인하세요.",
                path.display()
            );
        }
        return Ok(path);
    }
    let mut cfg = load(base)?;
    cfg.preset = id.into();
    cfg.event_url = selected.event_url;
    cfg.target_time = selected.target_time;
    cfg.text = selected.text;
    save(&path, &cfg)?;
    Ok(path)
}

pub fn setup(path: &Path) -> Result<Config> {
    let mut cfg = if path.exists() {
        load(path)?
    } else {
        serde_yaml_ng::from_str(TEMPLATE)?
    };
    if !cfg.missing().is_empty() && !io::stdin().is_terminal() {
        bail!(
            "참가자 정보가 필요합니다. 터미널에서 --setup을 실행하거나 AI에게 정보를 알려주세요. 설정 경로: {}",
            path.display()
        );
    }
    println!("참가자 정보를 입력합니다. 비밀번호·카드 정보는 브라우저에서 직접 입력하세요.");
    for (key, label) in REQUIRED {
        while cfg.attendee.get(key).is_none_or(|v| v.trim().is_empty()) {
            print!("{label}: ");
            io::stdout().flush()?;
            let mut answer = String::new();
            if io::stdin().read_line(&mut answer)? == 0 {
                bail!("입력이 종료되었습니다. 설정은 저장하지 않았습니다.");
            }
            let value = answer.trim();
            let value = if key == "play_riftbound_email" && ["동일", "same", "="].contains(&value)
            {
                cfg.attendee.get("email").cloned().unwrap_or_default()
            } else {
                value.to_string()
            };
            cfg.attendee.insert(key.into(), value);
        }
    }
    if cfg.attendee.get("phone").is_none_or(|v| v.is_empty()) && io::stdin().is_terminal() {
        print!("전화번호 (선택, Enter로 생략): ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        cfg.attendee.insert("phone".into(), answer.trim().into());
    }
    let current = cfg
        .purchase
        .unwrap_or(if cfg.items.premium_upgrade && cfg.items.main_event {
            Purchase::All
        } else if cfg.items.premium_upgrade {
            Purchase::StandardPremium
        } else if cfg.items.main_event {
            Purchase::StandardMain
        } else {
            Purchase::Standard
        });
    cfg.purchase = Some(current);
    if io::stdin().is_terminal() {
        println!("프리셋: {}", preset(&cfg.preset)?.name);
        loop {
            print!(
                "구매 구성: 1) Standard  2) Standard + Main  3) 전체  4) Standard + Premium (Enter: 현재 {:?}): ",
                current
            );
            io::stdout().flush()?;
            let mut answer = String::new();
            if io::stdin().read_line(&mut answer)? == 0 {
                bail!("입력이 종료되었습니다. 설정은 저장하지 않았습니다.");
            }
            cfg.purchase = Some(match answer.trim() {
                "" => current,
                "1" | "standard" => Purchase::Standard,
                "2" | "standard-main" => Purchase::StandardMain,
                "3" | "all" => Purchase::All,
                "4" | "standard-premium" => Purchase::StandardPremium,
                _ => {
                    println!("1, 2, 3, 4 중 선택하세요.");
                    continue;
                }
            });
            break;
        }
    }
    cfg.apply_purchase();
    save(path, &cfg)?;
    println!("참가자 정보 저장 완료: {}", path.display());
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn philadelphia_uses_its_own_collection_time_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("config.yaml");
        let madrid = Config::default();
        save(&base, &madrid).unwrap();
        let bytes = std::fs::read(&base).unwrap();
        let path = event_config(&base, PHILADELPHIA).unwrap();
        let cfg = load(&path).unwrap();
        assert!(cfg.event_url.contains("216831?sort=RECOMMENDED&COL=22439"));
        assert_eq!(cfg.target_time, "2026-12-09T23:00:00+09:00");
        assert_eq!(std::fs::read(&base).unwrap(), bytes);
        let edited = std::str::from_utf8(&bytes)
            .unwrap()
            .replace(DEFAULT_PRESET, PHILADELPHIA);
        std::fs::write(&path, edited).unwrap();
        assert_eq!(load(&path).unwrap().event_url, cfg.event_url);
        assert_eq!(load(&path).unwrap().target_time, cfg.target_time);
        std::fs::write(&path, format!("preset: {PHILADELPHIA}\n")).unwrap();
        assert_eq!(load(&path).unwrap().target_time, cfg.target_time);
    }
    #[test]
    fn preset_and_purchase_modes_resolve_without_changing_legacy_choices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        for (choice, expected) in [
            ("standard", vec!["Standard Admission"]),
            ("standard-main", vec!["Standard Admission", "Main Event"]),
            (
                "all",
                vec!["Standard Admission", "Main Event", "Premium Upgrade"],
            ),
        ] {
            std::fs::write(
                &path,
                format!("preset: {DEFAULT_PRESET}\npurchase: {choice}\n"),
            )
            .unwrap();
            let cfg = load(&path).unwrap();
            assert_eq!(cfg.plan(), expected);
            assert!(cfg.event_url.contains("COL=22361"));
            save(&path, &cfg).unwrap();
            assert_eq!(load(&path).unwrap().plan(), expected);
        }
        std::fs::write(
            &path,
            "items:\n  main_event: false\n  premium_upgrade: false\n",
        )
        .unwrap();
        assert_eq!(load(&path).unwrap().plan(), vec!["Standard Admission"]);
        std::fs::write(&path, "purchase: typo\n").unwrap();
        assert!(load(&path).is_err());
        std::fs::write(&path, "preset: typo\n").unwrap();
        assert!(load(&path).is_err());
    }
    #[test]
    fn round_trip_keeps_strings_and_unknown_settings_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut cfg = Config::default();
        for (key, _) in REQUIRED {
            cfg.attendee.insert(key.into(), "Test#123".into());
        }
        cfg.attendee
            .insert("phone".into(), "+82-10-0000-0000".into());
        cfg.extra
            .insert("custom".into(), serde_yaml_ng::Value::String("keep".into()));
        save(&path, &cfg).unwrap();
        let restored = load(&path).unwrap();
        assert!(restored.missing().is_empty());
        assert_eq!(restored.attendee, cfg.attendee);
        assert_eq!(restored.extra, cfg.extra);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
    #[test]
    fn example_is_valid_and_empty() {
        let cfg: Config = serde_yaml_ng::from_str(TEMPLATE).unwrap();
        cfg.validate().unwrap();
        assert_eq!(cfg.missing().len(), 5);
        assert!(cfg.attendee.values().all(String::is_empty));
    }
}
