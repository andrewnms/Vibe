<div align="center">

# kkode

### Everything you need to build software, together in one quiet window.

Coding agents · Terminals · Files

<br />

[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=for-the-badge)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/built_with-Rust-f97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platforms](https://img.shields.io/badge/macOS_·_Windows_·_Linux-111827?style=for-the-badge)](#-install)

<br />

**[📖 Docs](docs/)** &nbsp;·&nbsp;
**[🤝 Contributing](CONTRIBUTING.md)**

<br />

<sub>One small, fast, native app. No account. Nothing passes through our servers.</sub>

</div>

> [!NOTE]
> kkode is early. Things will change and some will break. The Windows and Linux builds are in beta.

<br />

## ✨ Why kkode

Working with a coding agent usually means a chat in one window, terminals in another and
the files it touched in a third. **kkode puts them in one window**: the conversation, its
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

There are no published builds yet. Build the app yourself (below), or package it with
`python3 packaging/package.py` (see [docs/platforms.md](docs/platforms.md)):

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
git clone <this repository> kkode
cd kkode
cargo run
```

On macOS, `packaging/bundle.sh` builds `dist/kkode.app`.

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
| 🤖 [Agents](docs/agents.md) | 🧰 [kkode Host](docs/host.md) |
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

kkode is open source under the [MIT License](LICENSE). Third-party components keep their
own licenses. Installers include the full notices, which
[`packaging/notices.py`](packaging/notices.py) generates.

<details>
<summary>Icons and origin</summary>
<br />

The file icons are from [Seti UI](assets/SETI-LICENSE), and the brand icons are from
[Simple Icons](assets/simple-icons/LICENSE.md).

kkode is a fork of [Vibe](https://github.com/govijr/vibe) by govijr, used under its MIT
License. It doesn't use the Vibe name or logo.

</details>

<br />

<div align="center">
<sub>Made with 🦀 and a lot of quiet. If kkode helps you, a ⭐ goes a long way.</sub>
</div>
