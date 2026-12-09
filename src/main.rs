mod browser;
mod clock;
mod config;
mod flow;
mod ui;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Rust Tixr 보조 도구 · 기본: 제어창, 자동 새로고침 끔, 결제 직전 정지"
)]
struct Args {
    #[arg(long, env = "TIXR_RUSH_CONFIG")]
    config: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "config",
        help = "행사별 설정 파일로 실행 (예: riftbound-2027-philadelphia)"
    )]
    preset: Option<String>,
    #[arg(long, conflicts_with_all = ["dry_run", "clock_only", "check_config", "cli"])]
    setup: bool,
    #[arg(long, help = "클릭 없이 실제 페이지·시계·로그인 상태 점검")]
    dry_run: bool,
    #[arg(long, help = "시계 동기화만 실행")]
    clock_only: bool,
    #[arg(long, help = "설정과 필수 참가자 정보 검증 (값은 출력하지 않음)")]
    check_config: bool,
    #[arg(long, help = "제어창 대신 터미널에서 예약 실행")]
    cli: bool,
    #[arg(long, help = "판매 시각 ISO8601 또는 +30")]
    target: Option<String>,
    #[arg(
        long,
        help = "자동 새로고침 켜기 (기본: 끔)",
        conflicts_with = "no_reload"
    )]
    reload: bool,
    #[arg(long, hide = true)]
    no_reload: bool,
    #[arg(long, help = "최종 결제 버튼 자동 클릭 허용 (기본: 끔)")]
    auto_pay: bool,
}

fn run() -> Result<()> {
    let args = Args::parse();
    ctrlc::set_handler(|| {
        eprintln!("\n중단했습니다. Chrome은 유지합니다.");
        std::process::exit(130);
    })?;
    let path = args.config.unwrap_or_else(config::default_path);
    if args.clock_only {
        println!("{}", serde_json::to_string_pretty(&clock::sync())?);
        return Ok(());
    }
    let path = match args.preset {
        Some(id) => config::event_config(&path, &id)?,
        None => path,
    };
    let mut cfg = if args.setup {
        config::setup(&path)?
    } else {
        config::load(&path)?
    };
    if let Some(target) = args.target {
        cfg.target_time = target;
    }
    clock::target(&cfg.target_time, 0.0)?;
    if args.check_config {
        cfg.require_attendee()?;
        println!(
            "설정 정상 · 참가자 정보 완료 · 자동 새로고침 기본 OFF · {}",
            path.display()
        );
        return Ok(());
    }
    if args.setup {
        browser::ensure(&cfg, "https://www.tixr.com/login")?;
        println!("Chrome에서 로그인 → Account / Payment Methods에서 카드 등록 및 기본값 지정.");
        println!("다음: tixr-rush --dry-run / 제어창: tixr-rush");
        return Ok(());
    }
    if args.dry_run {
        return flow::dry_run(&cfg);
    }
    cfg.require_attendee()?;
    if args.cli {
        flow::cli(cfg, args.reload, args.auto_pay)
    } else {
        ui::serve(cfg, path, args.reload, args.auto_pay)
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("오류: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_are_manual_reload_and_manual_payment() {
        let args = Args::try_parse_from(["tixr-rush"]).unwrap();
        assert!(!args.reload);
        assert!(!args.auto_pay);
        assert!(!args.cli);
        assert!(
            Args::try_parse_from(["tixr-rush", "--reload"])
                .unwrap()
                .reload
        );
        assert!(Args::try_parse_from(["tixr-rush", "--reload", "--no-reload"]).is_err());
    }
}
