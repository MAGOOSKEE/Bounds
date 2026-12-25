# Helping with Bounds

You do not have to write code to help.

- **Something is wrong?** [Tell us](https://github.com/MAGOOSKEE/Bounds/issues). Say which version you have (Settings,
  About), which Windows, and what you did just before. A screenshot helps.
- **An idea?** Open an issue as well. Say what you want to get done rather than only how, and look at
  [the plan](docs/ROADMAP.md) first.
- **A widget or a theme?** [This page](https://magooskee.github.io/Bounds/wiki/send.html) shows how to send one in for
  the store.

## Code

The [README](README.md) shows how to build Bounds. It needs a current Rust and the C++ build tools of Visual Studio.

- `src/main.rs` and `src/app/` are the program that stays running. It is plain Win32: no toolkit, no web view. Small and
  quick matters more than clever here.
- `src/bin/settings.rs` and `ui/` are the settings window, made with [Slint](https://slint.dev).
- `src/script.rs` and `vendor/lua/` run custom widgets.
- `site/` is the website, with the wiki and the store.

Before you send a pull request:

1. `cargo test --release --workspace` passes.
2. You have tried it on a real desktop, better still in a virtual machine: Bounds moves your icons about.
3. The code says what it does in plain words, and a changed feature is changed in the wiki too.
4. One thing at a time. A small change is looked at sooner than a large one. For something large, ask first.

What you send in is published under the licence of Bounds, the [GNU General Public License 3.0](LICENSE).
