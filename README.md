# tixr-rush

A single Rust binary for a local Tixr checkout control window. No Python, Playwright, Node.js, or Rust compiler is required to install the prebuilt release. Google Chrome / Chromium is required.

```sh
brew install zhuge-pickle/tap/tixr-rush
tixr-rush --setup
tixr-rush --dry-run
tixr-rush
```

The control window shows the Tixr server clock, NTP correction, countdown, and current browser state. Arm or stop the helper explicitly. Automatic reload and final payment are **off by default**. Captchas and queues require manual intervention. Local settings stay on your computer.

See [한국어 설치·사용 안내](README.ko.md) and [AI setup prompt](AI_PROMPT.ko.md). macOS ARM64/Intel and Linux ARM64/x86_64 releases are available. MIT license.

Default preset: `riftbound-2027-madrid`. In `~/.config/tixr-rush/config.yaml`, set `purchase: standard`, `purchase: standard-main`, or `purchase: all` (default). `--setup` also asks for this choice. Selected items share one cart and checkout.

Edit the preset, individual ticket checkboxes, attendee details, time, and quantity directly in the dashboard. Save applies the configuration to disk and the running helper. Settings lock while a reservation or checkout is in progress. `standard-premium` is also supported.

Philadelphia badge sales open December 9, 2026 at 9 AM EST (23:00 KST). Run `tixr-rush --preset riftbound-2027-philadelphia` after setup for a separate dashboard and settings file, or switch events in the dashboard and save.
