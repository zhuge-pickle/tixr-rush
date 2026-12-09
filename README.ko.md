# tixr-rush

Rust로 만든 Tixr 예매 보조 도구. Python, pip, Playwright, Node.js 없이 **실행 파일 하나 + Chrome**으로 동작합니다. macOS(Apple Silicon/Intel)와 Linux(ARM64/x86_64)를 지원합니다.

## 설치와 설정

```sh
brew install zhuge-pickle/tap/tixr-rush
tixr-rush --setup
tixr-rush --dry-run
tixr-rush
```

`--setup`은 빠진 참가자 정보를 터미널에서 질문하고 저장한 뒤 전용 Chrome 프로필을 엽니다. 영문 이름·성, 티켓 이메일, Riot ID, Play Riftbound 이메일이 필요하며 전화번호는 선택입니다. 기존 설정은 보존합니다. 로그인·카드 등록·OTP는 브라우저에서 직접 진행하세요.

macOS에서 Chrome이 없다면 `brew install --cask google-chrome`으로 설치하세요. Linux에서는 Chrome/Chromium을 설치하거나 `chrome_path`를 지정하세요. Homebrew는 미리 빌드한 바이너리를 설치하므로 Rust 컴파일러도 필요하지 않습니다.

AI에게 맡길 때는 [AI_PROMPT.ko.md](AI_PROMPT.ko.md)를 사용하세요. AI가 필요한 정보만 채팅으로 물어보고 설정에 직접 입력합니다.

## 구매 구성

기본 프리셋은 [Riftbound Regional Madrid 2027](presets/riftbound-2027-madrid.yaml)입니다. `~/.config/tixr-rush/config.yaml`에서 선택하세요.

```yaml
preset: riftbound-2027-madrid
purchase: all  # standard | standard-main | all
```

- `standard`: Standard Admission만
- `standard-main`: Standard Admission + Main Event
- `standard-premium`: Standard Admission + Premium Upgrade
- `all` (기본): Standard Admission + Main Event + Premium Upgrade

`tixr-rush` 대시보드에서 행사 프리셋을 선택하고 Standard·Main·Premium을 각각 체크한 뒤 **설정 저장 · 적용**을 누르세요. 참가자 정보, 예약 시각, Standard 수량, 새로고침 간격과 약관 옵션도 화면에서 수정합니다. 저장하면 config.yaml과 실행 중인 프로그램에 함께 반영되며 재시작할 필요가 없습니다. 추가 상품을 켜면 Standard도 자동 선택되고, Standard를 끄면 추가 상품도 해제됩니다. 저장 전에는 Standard가 필요합니다. 예약·장바구니 진행 중에는 설정 변경이 잠깁니다.

필라델피아는 `tixr-rush --preset riftbound-2027-philadelphia`로 별도 창을 열 수 있습니다. 최초 실행 시 기본 설정의 참가자 정보와 상품 구성을 같은 폴더의 `riftbound-2027-philadelphia.yaml`에 복사합니다. 필라델피아 배지 판매는 **2026년 12월 9일 23:00 KST**입니다. 대시보드 안에서 프리셋을 바꾸고 저장하면 해당 설정 파일이 선택한 행사로 전환됩니다.

`--setup`에서도 1/2/3/4로 선택합니다. 구성은 한 장바구니에 순서대로 담고 결제 한 번으로 진행합니다. 제어창에는 선택한 항목만 표시합니다. 파일을 외부 편집기로 직접 바꾼 경우에는 제어창을 다시 실행하세요. `purchase`가 기존 `items.main_event`·`items.premium_upgrade`보다 우선합니다. `purchase`가 없는 이전 설정은 기존 구성을 유지합니다. 프리셋이 URL·시각·항목 문구를 제공하며 명시적으로 적은 값은 그대로 사용합니다.

## 제어창

판매 전에는 보정 시각 기준 남은 시간을 밀리초까지, 판매 시각부터는 현재 한국 시각을 크게 표시합니다. 제어창은 예매 창을 1초마다 확인하고 동일 프로필의 임시 백그라운드 탭에서 Tixr 로그인 여부를 1분마다 확인합니다. 창 연결이나 로그인 확인에 문제가 있으면 상단에 빨간 경고를 표시합니다. Tixr가 사람 확인을 요청하면 **Tixr 계정 화면 열기**를 눌러 예매 프로필에서 직접 완료하세요. 자동 새로고침 또는 최종 결제가 꺼져 있으면 필요한 직접 조작을 표시합니다.

**예매 새 창 열기**를 누르면 같은 프로필에서 행사 페이지를 새 Chrome 창으로 열고 다시 연결합니다. 창이 끊겨 예약이 해제된 경우에는 예약 버튼을 다시 누르세요. 제어창은 예매용 Chrome과 별도로 실행되므로 예매용 Chrome 전체를 닫아도 새 창을 열 수 있습니다. 제어창까지 닫았다면 `tixr-rush`(필라델피아는 `tixr-rush --preset riftbound-2027-philadelphia`)로 제어창을 다시 엽니다. 추가 상품 화면에서는 기본 설정으로 **No Thanks**를 선택하며, 요청한 티켓이 포함된 제안이나 모호한 화면은 직접 확인하도록 멈춥니다.


`tixr-rush`를 실행하면 Chrome 앱 형태의 제어창과 이벤트 페이지가 열립니다. **실행만으로 구매를 시작하지 않습니다.**

- Tixr 서버 Date 헤더 기준 시각과 NTP 보정값, 오픈까지 남은 시간 표시
- 서버 Date 헤더는 1초 해상도라 표시 시각은 약 ±0.5초의 추정값입니다. 예약에는 NTP가 가능하면 NTP 보정 시각을 사용합니다. 동기화는 60초마다 갱신합니다.
- 한국 시각으로 예약 시각 수정 → **자동 구매 예약** 버튼으로 대기 시작
- 자동 새로고침은 기본 **OFF**. 정각에 예매 탭에서 F5를 누르면 열림을 감지합니다.
- 선택 순서는 **Standard Admission → Main Event → Premium Upgrade**입니다. 화면에 표시된 순서와 무관하게 앞 항목부터 진행합니다.
- 기본은 **최종 결제 직전 정지**. 실제 결제까지 원하면 체크박스를 켜고 예약 확인을 해야 합니다. 선택 완료를 확인하지 못한 항목이 있으면 자동 결제하지 않습니다.
- 캡차·대기열에서는 일시 정지하고 직접 해결한 뒤 재개합니다. 선행 조건이 충족되지 않거나 UI가 달라 진행이 막히면 수동으로 넘깁니다.
- 중지 버튼은 이후 자동 동작을 멈춥니다. 제어창 연결이 20초 끊기면 종료하며 Chrome과 장바구니는 유지합니다. 제어창을 닫아도 구매된 주문이 취소되지는 않습니다.

현재 기본 이벤트는 **Riftbound Regional Madrid**, 판매 시각은 **2026-12-09 17:00:00 KST**입니다. 판매 페이지의 선행 조건과 결제 내용을 반드시 확인하세요.

## 명령

```sh
tixr-rush                       # 제어창 (예약은 버튼으로 시작)
tixr-rush --setup               # 참가자 정보 질문·저장 + 로그인용 Chrome
tixr-rush --dry-run             # 페이지와 시계 확인, 구매 클릭 없음
tixr-rush --check-config        # 설정 검증, 개인정보 값은 출력하지 않음
tixr-rush --clock-only          # 시계 동기화 결과
tixr-rush --reload              # 제어창의 자동 새로고침을 켠 상태로 열기
tixr-rush --cli                 # 터미널에서 바로 예약 대기 (기본 no-reload)
tixr-rush --cli --reload        # 최소 1초 간격의 자동 새로고침
tixr-rush --cli --auto-pay      # 명시적으로 최종 결제까지 허용
tixr-rush --target '+30'        # 30초 후로 예약 시각 변경
```

`--target '+30'`은 실제 사이트에서 구매 동작을 할 수 있으므로 단순 점검에는 `--dry-run`을 사용하세요. 기존 `--no-reload`도 호환되지만 생략해도 같은 동작입니다.

## 설정과 개인정보

- 설정: `~/.config/tixr-rush/config.yaml` (`XDG_CONFIG_HOME` 지원)
- 다른 설정: `--config /path/to/config.yaml` 또는 `TIXR_RUSH_CONFIG`
- 로그·스크린샷: `~/.local/state/tixr-rush/logs/` (`XDG_STATE_HOME` 지원)
- Chrome 프로필: `~/.tixr-rush-profile`

[config.example.yaml](config.example.yaml)이 전체 설정 예제입니다. `config.yaml`은 권한 `600`으로 저장하며 공유·커밋하지 않습니다. 화면 캡처에도 개인정보가 포함될 수 있으므로 로그 폴더를 공개하지 마세요. Python 버전에서 옮길 때 기존 설정을 새 경로로 복사하고 `--check-config`로 확인하세요.

제어창 서버는 loopback에만 바인딩되며 실행마다 생성한 토큰으로 제어 요청을 인증합니다. 캡차 우회, 숨은 API, 다중 예매 세션을 사용하지 않습니다. Tixr 정책상 자동화가 제한될 수 있으며 실제 주문 결과는 보장하지 않습니다. 취소·환불은 행사 주최자의 정책을 따릅니다.

## 개발과 검증

```sh
cargo test --locked
cargo clippy --all-targets -- -D warnings
TIXR_TEST_CHROME=/path/to/chrome cargo test --locked -- --ignored --test-threads=1
cargo build --release --locked
```

브라우저 통합 테스트는 임시 프로필의 로컬 HTML만 사용합니다. 순서가 다른 카드와 선행 조건, 기본 결제 정지, 명시적 자동 결제의 중복 방지, 캡차·대기열 정지, 자동 새로고침 기본 OFF를 검증합니다. 실제 행사에서 판매가 열린 이후의 UI·결제·취소는 별도 확인이 필요합니다.

GitHub Actions가 네 플랫폼을 빌드하고 태그(`v*`) 릴리스에 실행 파일과 SHA256 체크섬을 게시합니다. MIT License.
