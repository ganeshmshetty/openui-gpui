# Install and run openui-gpui

These instructions take a clean clone to the native chat demo on macOS and
Linux. Building and testing are headless; only the final `cargo run --example
chat` step opens a desktop window.

The workspace pins `rust-version = "1.85"` and uses Rust 2024 edition. CI tracks
stable Rust and runs the GPUI crates on macOS; the Linux job covers the
engine crates only. See [.github/workflows/ci.yml](.github/workflows/ci.yml).

## macOS

GPUI 0.2.2 renders through Metal, so it needs the full Xcode application and the
Metal compiler. Use a current Xcode (the CI runner's `macos-latest` image is the
tested baseline; Xcode 26 or newer is recommended). From Xcode 26 onward the
Metal compiler is a separate component; on older Xcode it is bundled.

1. Install Xcode from the App Store or [developer.apple.com](https://developer.apple.com/download/all/),
   launch it once, and install the Command Line Tools:

   ```sh
   xcode-select --install
   sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer
   ```

2. Install the Metal toolchain and verify it. This is the same component CI
   installs:

   ```sh
   sudo xcodebuild -downloadComponent MetalToolchain
   xcrun -sdk macosx metal --version
   ```

   The version command must print an Apple Metal version. If Xcode has never
   run, `sudo xcodebuild -runFirstLaunch` and `sudo xcodebuild -license accept`
   may also be needed.

3. Install CMake. GPUI's HTTP client pulls a TLS stack (`rustls` →
   `aws-lc-sys`) that builds with CMake, and Xcode does not ship it:

   ```sh
   brew install cmake   # or install from https://cmake.org/download/
   cmake --version
   ```

4. Install stable Rust with rustup (1.85 or newer):

   ```sh
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   . "$HOME/.cargo/env"
   rustup default stable
   rustc --version
   ```

## Linux

GPUI 0.2.2 defaults to both Wayland and X11 and renders through Vulkan. Its
`test-support` feature enables both backends, so install both toolkits even if
you only use one desktop session.

On Debian/Ubuntu (verified package names on Ubuntu 24.04):

```sh
sudo apt update
sudo apt install -y \
  build-essential pkg-config cmake \
  libfreetype-dev libfontconfig-dev \
  libwayland-dev wayland-protocols \
  libxkbcommon-dev libxkbcommon-x11-dev \
  libx11-dev libx11-xcb-dev libxcb1-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libvulkan1 mesa-vulkan-drivers
```

- `cmake` is required by GPUI's HTTP client stack (`reqwest` → `rustls` →
  `aws-lc-sys`); the OpenUI crates do not select it directly.
- `libvulkan1` is the loader and `mesa-vulkan-drivers` supplies a Vulkan driver
  (including lavapipe on machines without a discrete GPU). `libvulkan-dev` is
  not required by this build; `ash` loads the Vulkan loader dynamically.
- `clang`/`libclang-dev` are only needed when a dependency enables `bindgen`
  (for example aws-lc's FIPS feature). The default workspace build does not, so
  they are not required for `cargo build` or `cargo test --workspace`. If you
  enable such a feature, install `clang libclang-dev` and point `LIBCLANG_PATH`
  at the library if it is not found automatically.
- On Fedora, Arch, or another distribution, install the equivalents of the
  packages above; names differ.

Then install stable Rust:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
rustup default stable
rustc --version
```

## Clean-clone verification

From a fresh clone, run these three commands in order:

```sh
git clone https://github.com/ganeshmshetty/openui-gpui.git
cd openui-gpui

cargo build
cargo test --workspace
cargo run --example chat
```

- `cargo build` builds the workspace, including the `openui-gpui-chat` binary.
- `cargo test --workspace` runs the engine, macro, runtime, UI, and example
  tests. It enables GPUI's `test-support` feature, which is why Linux needs both
  Wayland and X11 development packages.
- `cargo run --example chat` opens the native window. It is the only GUI step
  and needs a desktop session with Metal on macOS or Vulkan on Linux.

The narrower commands CI uses are useful for faster iterations:

```sh
cargo fmt --all -- --check
cargo test -p openui-gpui-core -p openui-gpui-macros
cargo test -p openui-gpui -p openui-gpui-ui       # macOS CI
cargo check -p openui-gpui-chat                   # macOS CI
```

CI runs the runtime and UI tests on macOS; the Linux job only tests
`openui-gpui-core` and `openui-gpui-macros`. Linux GPUI builds are supported by
GPUI 0.2.2 but are not currently exercised by this repository's CI.

## Offline demo (no API key)

The chat app works with zero configuration and no network access. Start it with:

```sh
cargo run --example chat
```

The status pill reads **Demo**. Pick one of the five scripted examples in the
sidebar or the empty-state cards:

| Example | What it demonstrates |
| --- | --- |
| Weekend in Tokyo | Tabs, lists, metrics, and action buttons |
| Q4 Revenue Dashboard | KPI cards and native canvas charts |
| Team Offsite Form | Validated form fields that submit real state |
| Compare Rust GUI Frameworks | Sortable table, code sample, and follow-up chips |

Each demo streams its program in chunks and answers its own buttons and forms
with scripted follow-ups. With no key configured, no model request is made.

Optional demo switches:

```sh
# Auto-start one scripted example by title or prompt
OPENUI_CHAT_EXAMPLE="Q4 Revenue Dashboard" cargo run --example chat

# Open the settings sheet or dark theme at launch
OPENUI_CHAT_SETTINGS=1 cargo run --example chat
OPENUI_CHAT_DARK=1 cargo run --example chat

OPENUI_REDUCE_MOTION=1 cargo run --example chat
```

## Live SSE streaming (optional)

Set an OpenAI-compatible key and the same window switches to **Live**:

```sh
OPENUI_API_KEY=sk-... cargo run --example chat
# OPENAI_API_KEY is also accepted
OPENAI_API_KEY=sk-... cargo run --example chat
```

These are the only live-streaming environment variables in this revision. A key
saved in the in-app Settings sheet takes precedence over both; otherwise
`OPENUI_API_KEY` is checked before `OPENAI_API_KEY`.

Provider, base URL, and model are configured in the Settings sheet, not through
environment variables. Defaults:

| Provider | Base URL | Model |
| --- | --- | --- |
| OpenUI Gateway | `https://api.thesys.dev/v1` | `google/gemini-3.6-flash-free` |
| OpenAI | `https://api.openai.com/v1` | `gpt-5.6-luna` |
| OpenRouter | `https://openrouter.ai/api/v1` | `meta/muse-ember-1.1:free` |
| OpenCode | `https://opencode.ai/inference/openai/v1` | `deepseek-v4.1-flash` |
| OpenCode Go | `https://opencode.ai/inference/go/openai/v1` | `gpt-6-luna` |

OpenCode Console's free-tier chat models are restricted to the OpenCode client,
so this app defaults to a paid fast model there. Settings are persisted at
`$XDG_CONFIG_HOME/openui-gpui/settings.json`, or
`~/.config/openui-gpui/settings.json` when `XDG_CONFIG_HOME` is unset. The
request goes to `<base URL>/chat/completions` and expects an SSE stream.

## Troubleshooting

**`error: cannot execute tool 'metal' due to missing Metal Toolchain`**

The Metal compiler is not installed for the selected Xcode. Run:

```sh
sudo xcodebuild -downloadComponent MetalToolchain
xcrun -sdk macosx metal --version
```

**`xcrun: error: unable to find utility "metal"`**

`xcode-select` is probably pointing at the Command Line Tools instead of the
full Xcode application. Check and fix it:

```sh
xcode-select -p
sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer
```

**Linux: a `pkg-config` error for `xkbcommon` (or `wayland-client`, `freetype2`, `fontconfig`)**

A development package is missing. Re-run the Debian/Ubuntu install command and
check each module:

```sh
pkg-config --modversion xkbcommon wayland-client freetype2 fontconfig
```

If the libraries are in a non-standard prefix, add that prefix's
`lib/pkgconfig` directory to `PKG_CONFIG_PATH`.

**Linux: `aws-lc-sys` build failure mentioning CMake**

Install `cmake` and confirm it is on `PATH`:

```sh
cmake --version
```

**Linux: `error while loading shared libraries: libvulkan.so.1`**

Install the Vulkan loader and a driver:

```sh
sudo apt install libvulkan1 mesa-vulkan-drivers
```

A VM without GPU passthrough can use Mesa's lavapipe software driver from
`mesa-vulkan-drivers`; installing an X server alone is not enough because GPUI
needs a Vulkan device.

**`openui-gpui-chat: could not open the window` on a headless machine**

The build and test steps do not open a window, but the example does. Run it in a
graphical macOS or Linux desktop session (physical display, VNC, or a forwarded
session). Headless CI is suitable for `cargo build` and `cargo test --workspace`;
it is not suitable for `cargo run --example chat` unless a display and Vulkan
device are provided.

**The first build is slow or runs out of disk**

GPUI and the chat example pull in large Rust, C, and Objective-C dependencies.
Plan for roughly 16 GiB in `target/` (this checkout's debug target measured
about 19 GiB); keep at least 20 GiB free. CI budgets 60 minutes for the macOS
GPUI job; the first local build is expected to be substantially longer than
later incremental builds. `cargo clean` reclaims the space, and
`CARGO_TARGET_DIR` can move it to another volume.

**`rustc` is too old**

The workspace requires Rust 1.85 or newer:

```sh
rustup update stable
rustup default stable
```
