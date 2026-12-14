<div align="center">

<!-- <img width="470" height="155" alt="vibe-wordmark-cutout" src="https://github.com/user-attachments/assets/24fa8318-8c9e-4b3a-9056-d2124c7411f8" /> -->

# Vibe

### Everything you need to build software, together in one quiet window.

Coding agents · Terminals · Files

<br />

[![Latest release](https://img.shields.io/github/v/release/govijr/Vibe?style=for-the-badge&label=release&color=8b5cf6)](https://github.com/govijr/Vibe/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=for-the-badge)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/built_with-Rust-f97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platforms](https://img.shields.io/badge/macOS_·_Windows_·_Linux-111827?style=for-the-badge)](#-install)

<br />

**[⬇️ Download](https://github.com/govijr/Vibe/releases/latest)** &nbsp;·&nbsp;
**[📖 Docs](docs/)** &nbsp;·&nbsp;
**[🤝 Contributing](CONTRIBUTING.md)** &nbsp;·&nbsp;
**[🐛 Report a bug](https://github.com/govijr/Vibe/issues/new/choose)**

<br />

<sub>One small, fast, native app. No account. Nothing passes through our servers.</sub>

</div>

> [!NOTE]
> Vibe is early. Things will change and some will break. The Windows and Linux builds are in beta.

<br />

## ✨ Why Vibe

Working with a coding agent usually means a chat in one window, terminals in another and
the files it touched in a third. **Vibe puts them in one window**: the conversation, its
terminals and a file reader, with as many workspaces as you like a keystroke apart.

<table>
<tr>
<td width="50%" valign="top">

### 🤖 Bring your own agent
Drives any agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com),
including Claude Code, Codex and OpenCode. No account, no middleman.

</td>
<td width="50%" valign="top">

### ⚡ Native and fast
Built in Rust on [GPUI](https://www.gpui.rs), with Alacritty's terminal engine and the
OS's own web view. No Electron.

</td>
</tr>
</table>

## 📦 Install

Grab the installer for your platform from the
**[latest release](https://github.com/govijr/Vibe/releases/latest)**:

| Platform | Package |
| :-- | :-- |
|  **macOS** 13+ (Apple silicon and Intel) | `.dmg` |
| 🪟 **Windows** 10 1809+ (x64) | `.zip` |
| 🐧 **Linux** x86-64 | `.deb` or tarball |

Installed copies don't update themselves; install a newer build over the old one.

## 🛠️ Build from source

You need current stable Rust, Git, and your platform's C/C++ toolchain
(Xcode Command Line Tools on macOS, Visual Studio Build Tools on Windows).

```sh
git clone https://github.com/govijr/Vibe.git
cd Vibe
cargo run
```

Run the tests:

```sh
cargo test --locked -- --test-threads=1
```

> [!TIP]
> Linux needs some system libraries first. See [docs/platforms.md](docs/platforms.md) for
> the full list and per-platform notes.

## 📚 Documentation

| | |
| :-- | :-- |
| 🤖 [Agents](docs/agents.md) | 🧰 [Vibe Host](docs/host.md) |
| 💻 [Platforms and building](docs/platforms.md) | 🚀 [Releasing](RELEASING.md) |

<details>
<summary><b>🗂️ Repository layout</b></summary>
<br />

| Path | What's in it |
| :-- | :-- |
| `src/` | The desktop app (Rust, GPUI) |
| `packaging/` | Installers, icons and third-party notices |
| `docs/` | User documentation |
| `vendor/` | Patched copies of upstream crates |

</details>

## 🤝 Contributing

Bug reports, ideas and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md)
before you start, and please follow our [Code of Conduct](CODE_OF_CONDUCT.md).

> [!IMPORTANT]
> To report a security issue, don't open a public issue. See [SECURITY.md](SECURITY.md).

## 📄 License

Vibe is open source under the [MIT License](LICENSE). Third-party components keep their
own licenses. Installers include the full notices, which
[`packaging/notices.py`](packaging/notices.py) generates.

<details>
<summary>Icons and trademark</summary>
<br />

The file icons are from [Seti UI](assets/SETI-LICENSE), and the brand icons are from
[Simple Icons](assets/simple-icons/LICENSE.md).

The Vibe name and logo are not covered by the MIT license. If you distribute a modified version,
please give it a different name.

</details>

<br />

<div align="center">
<sub>Made with 🦀 and a lot of quiet. If Vibe helps you, a ⭐ goes a long way.</sub>
</div>
